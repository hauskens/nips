# nips — implementation plan

A flake that exports IP ranges published by providers (Cloudflare, GitHub, …) as
plain Nix data, kept fresh by a scheduled job. The updater is a Rust CLI; the
flake side is a little Nix.

```nix
inputs.nips.url = "github:you/nips";
# …
inputs.nips.ranges.cloudflare.v4            # [ "173.245.48.0/20" … ]
inputs.nips.ranges.github.groups.hooks.all  # v4 ++ v6
inputs.nips.lib.pfTable "cloudflare" inputs.nips.ranges.cloudflare.v4
```

## Why it is shaped like this

Two problems drive the whole design. Keep them in mind; most decisions below
fall out of them.

1. **Mutable URLs make bad flake inputs.** `https://www.cloudflare.com/ips-v4`
   can change at any time, but `flake.lock` pins a hash. Once upstream changes,
   anyone without the old copy cached (a fresh machine, a CI runner) gets a
   hash mismatch. So consumers never fetch: a job fetches, and **commits
   normalized snapshots to `data/`**. The flake only reads files in the repo.
2. **These lists are used as allowlists.** If Cloudflare serves an error page
   once and that becomes the list, someone's firewall closes. So the updater is
   a **safety gate**: a provider's snapshot is only replaced by data that
   passes every check, and the old one stays otherwise.

## Invariants (the tests should prove these)

- A snapshot on disk is always valid: never empty, never partial, never
  half-written.
- A failing provider never blocks the others, but the run still exits non-zero.
- Running twice with unchanged upstream data produces **no diff** (no bumped
  dates, stable ordering, stable formatting).
- Every entry is a canonical CIDR (`10.0.0.0/8`, never `10.0.0.1/8`) of the
  family its list claims.
- The flake's data outputs need no nixpkgs and no `system`.

## Repository layout (target)

```
nips/
├── Cargo.toml, Cargo.lock
├── src/
│   ├── main.rs        # CLI (clap): `update`, `check`
│   ├── lib.rs
│   ├── model.rs       # Snapshot, Ranges, Source
│   ├── parse.rs       # one parser per upstream format
│   ├── normalize.rs   # dedupe, sort, split v4/v6
│   ├── validate.rs    # the safety gate
│   ├── fetch.rs       # HTTP, behind a trait
│   └── update.rs      # orchestration: per provider, compare, write
├── tests/fixtures/    # saved upstream responses
├── sources.toml       # provider → urls, format, terms
├── data/              # generated snapshots (committed)
├── lib/
│   ├── ranges.nix     # data/*.json → attrset (builtins only)
│   └── formats.nix    # pf / nftables / iptables / nginx renderers
├── flake.nix
└── .github/workflows/update.yml
```

## Data format

One file per provider, `data/<provider>.json`, pretty-printed, one entry per
line so `git diff` shows exactly which prefixes changed:

```json
{
  "source": ["https://www.cloudflare.com/ips-v4", "https://www.cloudflare.com/ips-v6"],
  "terms": "Published by Cloudflare for allowlisting: https://www.cloudflare.com/ips/",
  "updated": "2026-12-14",
  "v4": ["103.21.244.0/22", "…"],
  "v6": ["2400:cb00::/32", "…"],
  "groups": {}
}
```

`groups` is for providers with sub-lists (GitHub: `hooks`, `actions`, `web`, …),
each `{ "v4": [], "v6": [] }`. The top-level `v4`/`v6` are always the union of
the groups (or just the list, for providers without groups).

---

## Milestones

Each milestone ends with something that runs and is tested. Do them in order;
the early ones are pure functions with no I/O, which makes them the easiest to
test and the best place to learn the types.

### 0. Project skeleton

- `cargo init --name nips` (bin crate; you will add a `lib.rs` next to `main.rs`
  so integration tests can reach the logic).
- `devenv shell` → `cargo run` prints hello. `git commit` runs rustfmt + clippy.
- Add dependencies with `cargo add` as you need them, not all up front.

**Learn:** bin + lib in one crate, and why `tests/` can only see `lib.rs`.

### 1. The model — `model.rs`

Types for a provider snapshot and its ranges, round-tripping through JSON.

- `Ranges { v4: Vec<Ipv4Net>, v6: Vec<Ipv6Net> }`, and `Snapshot { source,
  terms, updated, v4, v6, groups: BTreeMap<String, Ranges> }`.
- Crates: `serde` (derive), `serde_json`, `ipnet` (enable its `serde` feature;
  `Ipv4Net`/`Ipv6Net` parse and print CIDRs for you).
- Think about the date: a `String` is fine to start; `jiff` or `time` if you want
  a real type.

**Test:** deserialize the example JSON above, serialize it back, get identical
text. (This is your "no diff" invariant in miniature — `BTreeMap` rather than
`HashMap` is what makes key order stable.)

**Learn:** serde derive, `#[serde(flatten)]` (could `v4`/`v6` at the top level
be a flattened `Ranges`?), why ordered maps matter for reproducible output.

### 2. Parsers — `parse.rs`

Turn a response body into networks. Two formats to start:

- `lines`: one CIDR per line, ignore blanks and `#` comments (Cloudflare).
- `github-meta`: JSON object; every key whose value is a non-empty list of
  CIDRs becomes a group (`hooks`, `web`, `actions`, …). Other keys
  (`ssh_keys`, `domains`, booleans) are skipped.

Design questions to answer yourself:

- An `enum Format { Lines, GithubMeta }` with a `match`, or a `trait Parser`?
  (Hint: the enum is simpler and you can `#[derive(Deserialize)]` it straight
  from `sources.toml`. A trait earns its keep only if formats come from
  outside the crate.)
- What does a parser return? Something like `BTreeMap<String, Vec<IpNet>>`,
  using `""` for "no group", keeps both formats on one shape.
- **Reject non-canonical prefixes.** `"10.0.0.1/8".parse::<IpNet>()` succeeds;
  compare with `net.trunc()` and return an error instead of silently fixing it —
  host bits set means the data is not what you think it is.

**Test:** save real responses into `tests/fixtures/` with
`curl -s https://www.cloudflare.com/ips-v4 > tests/fixtures/cloudflare-v4.txt`
(and `https://api.github.com/meta`). Assert counts and a few known entries.
Add hand-written bad fixtures: an HTML error page, a host-bits prefix, an empty
body.

**Learn:** `str::lines`, `split_once`, `serde_json::Value` walking, `FromStr`,
error types with `thiserror` (one `enum ParseError` with the line number in it).

### 3. Normalize — `normalize.rs`

From parsed groups to a `Snapshot`'s ranges.

- Split each group into v4/v6, dedupe, sort. (`BTreeSet` does both at once.)
- Top-level lists = union of all groups.
- Do **not** aggregate adjacent prefixes: keep upstream's prefixes as-is, so a
  diff maps to what the provider actually changed.

**Test:** duplicates across groups appear once in the union; the order is the
same whatever the input order (try shuffled input).

**Learn:** `BTreeSet`, `Ord` on network types, iterator chains
(`partition_map`-style splitting without `itertools`, or with it).

### 4. The safety gate — `validate.rs`

`fn validate(new: &Snapshot, old: Option<&Snapshot>, max_shrink: f64) -> Result<(), ValidationError>`

Reject when:

- the snapshot has no prefixes at all;
- any group is empty;
- the total prefix count dropped by more than `max_shrink` (default 20 %)
  compared to the previous snapshot;
- a group that existed before is gone.

**Test:** table-driven — one `#[test]` with a list of `(old, new, expected)`
cases, or one small test per rule. This module should have the most tests in
the crate; it is the part that protects firewalls.

**Learn:** designing an error enum whose `Display` messages tell an operator
what to do ("shrank from 22 to 3 prefixes (>20 %); rerun with `--max-shrink 1`
to accept").

### 5. Fetching — `fetch.rs`

- `trait Fetch { fn get(&self, url: &str) -> Result<String, FetchError>; }`
- Real implementation with `reqwest` (`blocking` feature is plenty here — no
  need for async), a `User-Agent` (GitHub's API requires one), a timeout, and an
  error on non-2xx.
- A fake implementation for tests that returns fixture contents by URL
  (`HashMap<String, String>`).

**Learn:** traits as seams for testing, `Box<dyn Fetch>` vs generics
(`fn run<F: Fetch>(…)`), reqwest's error handling. Optional: try the
`async` + `tokio` version and fetch all providers concurrently — then decide
whether it was worth it.

### 6. Orchestration — `update.rs`

For each provider in `sources.toml`:

1. fetch every URL, parse with its format, merge;
2. normalize into a new snapshot;
3. load the old snapshot (if any) and validate;
4. **if the ranges are unchanged, do nothing** — keep the old `updated` date;
5. otherwise set `updated` to today and write the file **atomically** (write
   `foo.json.tmp`, then `rename`), so a crash never leaves half a file;
6. on any error: report it, keep the old file, carry on with the next provider.

Return a summary; the CLI exits non-zero if any provider failed.

**Test:** with the fake fetcher and a `tempfile::TempDir`:
- first run writes files; second identical run changes nothing (compare
  bytes and mtimes);
- an upstream that returns garbage leaves the old file byte-identical and is
  reported as failed, while another provider in the same run still updates.

**Learn:** `std::fs::rename` atomicity, `tempfile`, error aggregation (collect
per-provider `Result`s instead of `?`-ing out early).

### 7. Sources & CLI — `sources.toml`, `main.rs`

```toml
[cloudflare]
urls = ["https://www.cloudflare.com/ips-v4", "https://www.cloudflare.com/ips-v6"]
format = "lines"
terms = "Published by Cloudflare for allowlisting: https://www.cloudflare.com/ips/"

[github]
urls = ["https://api.github.com/meta"]
format = "github-meta"
terms = "GitHub REST API, GitHub Terms of Service"
```

TOML because both sides read it: Rust with the `toml` crate, Nix with
`builtins.fromTOML` (the flake check uses it to assert every source has a
snapshot).

CLI with `clap` (derive):

```
nips update [PROVIDER…] [--data-dir data] [--sources sources.toml] [--max-shrink 0.2]
nips check  [--data-dir data]          # validate committed files, no network
```

`check` is what `nix flake check` runs inside the sandbox, so it must not touch
the network.

**Learn:** clap derive with subcommands, exit codes (`std::process::ExitCode`),
`anyhow` in `main` vs typed errors in the library.

### 8. The Nix side

Hand-written Nix, no Rust involved:

- `lib/ranges.nix`: `builtins.readDir ../data` → for each `*.json`,
  `builtins.fromJSON` → `{ v4; v6; all = v4 ++ v6; groups.<g>.{v4,v6,all}; meta = { source; terms; updated; }; }`.
  **builtins only** — it must work without nixpkgs.
- `lib/formats.nix`: small string renderers, e.g.
  - `pfTable name cidrs` → `table <name> const { … }`
  - `iptablesAccept { ports; chain ? "nixos-fw"; … } cidrs` (pick `iptables` vs
    `ip6tables` per entry — look at nix-config's `traefik-edge.nix` for the
    version you already use)
  - `nginxRealIpFrom cidrs`, `lines cidrs`
- `flake.nix` outputs:
  - `ranges` and `lib` at the top level (not per system);
  - `packages.<system>.default`: the CLI via `rustPlatform.buildRustPackage`
    with `cargoLock.lockFile = ./Cargo.lock` (runs your tests during the build);
  - `checks.<system>.data`: `runCommand` that runs `nips check --data-dir ${./data}`;
  - `checks.<system>.sources`: every key of `fromTOML sources.toml` exists in
    `ranges`.

**Test:** `nix flake check`; `nix eval .#ranges.cloudflare.v4`;
`nix eval --raw .#lib.pfTable --apply 'f: f "cf" [ "10.0.0.0/8" ]'`.

**Learn:** the difference between system-independent outputs and
`packages.<system>`, `buildRustPackage`, why `./data` in a check is a store
path snapshot of the repo.

### 9. Scheduled updates — `.github/workflows/update.yml`

- Triggers: `schedule` (daily cron) and `workflow_dispatch`.
- Steps: checkout → install Nix → `nix run . -- update` (don't fail the step
  yet; remember its exit code) → `nix flake check` → if `data/` changed, open
  or update a PR (e.g. `peter-evans/create-pull-request`, fixed branch name so
  repeated runs update one PR) → finally fail the job if the update reported
  failures, so a broken provider shows red even though the others got a PR.
- `permissions: contents: write, pull-requests: write`.
- A PR rather than a direct push: for allowlists, a human seeing
  "Cloudflare removed a /20" before it reaches a firewall is the point.
- Gotcha: PRs opened with the default `GITHUB_TOKEN` don't trigger other
  workflows, so run `nix flake check` in this same job.

### 10. Consume it from nix-config

Replace `hosts/common/optional/cloudflare-ips.nix` and the two
`cloudflare-ips-v*` inputs with `inputs.nips.ranges.cloudflare` in `flake.nix`
(bsd-fw), `traefik.nix` and `traefik-edge.nix`. The pf table becomes
`inputs.nips.lib.pfTable "cloudflare" inputs.nips.ranges.cloudflare.v4`.

---

## Stretch goals

- **Country lists from RIPE** (`delegated-ripencc-extended-latest`) — replaces
  nix-config's `ip_norway.txt` with a source you can redistribute. A nice
  algorithm exercise: IPv4 rows give a start address and an address *count*,
  which is not always a power of two, so you need a range → minimal CIDR list
  conversion. Groups per country code.
- **AWS** (`ip-ranges.json`, thousands of prefixes): groups per service, maybe
  per region — a test of how your group design scales.
- **A `nixosModules.default`** — only once two hosts need the same firewall
  snippet.
- **Property tests** (`proptest`): normalizing is idempotent; parse → print →
  parse round-trips.

## Licensing notes

Ranges are facts; providers publish these lists for exactly this use. Record
`terms` per source anyway, license the code (MIT) separately from `data/`, and
add a short `DATA.md` listing each source and its terms. Avoid committing
GeoIP database exports (GeoLite2, IP2Location) — use RIR data instead.
