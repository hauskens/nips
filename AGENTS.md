# nips: notes for working on the code

User-facing docs are in `README.md`; keep it short and about using the flake.
Implementation details, the data pipeline, checks and rationale go here.

## Layout

- `src/`: the Rust CLI (`nips`) that fetches upstream sources and writes `data/`.
  - `model.rs`: `ProviderKind` (also the CLI argument and the `data/<kind>.json`
    name), `Provider`, `Group`, `Ranges`, `Tag`.
  - `upstream.rs`: the `Upstream` trait each provider implements (`sources`,
    `terms`, `tags`, `group_tags`, `volatile_groups`, `aggregate`) and
    `fetch_ranges`, the only network code.
  - `parse.rs`: `Format` and the shared `Lines` parser; `iana.rs`
    and `geofeed.rs` are the format-specific ones. Parsers return `Grouped`
    (group name → `Parsed`; `""` = ungrouped, union only).
  - `snapshot.rs`: building a `Provider` from parsed groups, comparing with the
    stored snapshot, the CLI's guards, writing atomically.
- `data/`: generated snapshots. Never edit by hand. All ranges live here and
  come from a published upstream, even ones that never change (multicast):
  never hardcode ranges in the CLI or in Nix. Not under the project's MPL-2.0:
  `data/NOTICE` defers to each upstream's `terms`, so keep `terms` accurate.
  `nix/ranges.nix` loads only `*.json`, so non-JSON files here are ignored.
- `nix/`: the library (`default.nix` wires `core`, `ranges`, `sets`, `presets`,
  `formats`, `limits`), `tests.nix` (evaluation tests) and `checks.nix`
  (everything `nix flake check` runs).
- `tests/fixtures/`: trimmed real upstream files used by Rust tests.

## Adding a provider

See [`docs/adding-a-provider.md`](docs/adding-a-provider.md): finding the
source, checking its licensing, designing names and tags, implementing,
generating the data, and the PR checklist.

## Data sources

`special` comes from the IANA IPv4/IPv6 Special-Purpose Address Registries
(CSV), plus multicast from the IANA IPv4/IPv6 Address Space Registries (CSV),
which the special-purpose ones do not list. Only their `Multicast` rows are
used (IPv4's sixteen abbreviated `224/8`…`239/8` rows are merged into
`224.0.0.0/4`); a feed without one is rejected. Note the IPv6 file is
`ipv6-address-space-1.csv`: the name without `-1` is a 404. Each
special-purpose registry row lands in a group:

- well-known blocks get stable names: `rfc1918`, `ula`, `cgnat`, `loopback`,
  `link-local`, `documentation`, `multicast`, so consumers' references survive
  IANA renames;
- everything else gets its slugified IANA name (`benchmarking`, `as112-v4`, …),
  so new IANA entries show up automatically as a new group in the update PR;
- `non-global` (Globally Reachable = False) and `reserved-by-protocol` are
  derived from the registry's flag columns.

Every group is tagged with the RFCs it cites (`rfc1918`, `rfc6598`, …), and its
IANA name is kept as `comment` (`meta.comment` in Nix).

`cloudflare-egress` is Cloudflare's RFC 8805 geofeed,
`https://api.cloudflare.com/local-ip-ranges.csv` (`src/geofeed.rs`):

- rows are `prefix,country,region,city,postal`; only prefix and country are used;
- country codes are validated against ISO 3166-1 with `celes` (which includes
  `XK`, Kosovo); an unknown code, malformed prefix or duplicate rejects the feed;
- each country is a group named by its lowercase alpha-2 code, tagged
  `country-xx`, commented with the country name; an empty country means "do not
  geolocate" and goes to the ungrouped union;
- `aggregate()` merges adjacent prefixes (about 152k rows → 78k prefixes);
- `volatile_groups()`: countries come and go, so removals only warn;
- almost none of it overlaps `cloudflare`'s ranges. Keep it a separate provider
  and never tag it `proxy`, or `trusted-proxies-cloudflare` would trust WARP
  users' `X-Forwarded-For`;
- Cloudflare gives no explicit licence; `terms` says so.

## Updating the data

```sh
nips check      # fetch and compare, write nothing (exit 1 if something differs)
nips generate   # write new/changed snapshots; unchanged ones are left alone
```

In the devenv shell the same run as tasks, building the CLI first:

```sh
devenv tasks run --show-output nips:check
devenv tasks run --show-output nips:generate --input args="cloudflare --allow-large-change"
```

Guards, shared by both:

- a group disappearing is refused, because consumers reference groups by name;
  `--allow-group-removal` accepts it. Providers with `volatile_groups()` only warn;
- a provider's prefix count halving or growing more than fivefold
  (`snapshot::size_jump`, `MAX_SHRINK`/`MAX_GROWTH`) is refused, as it usually
  means a truncated or broken upstream; `--allow-large-change` accepts it.

CI: `.github/workflows/update-data.yml` runs daily (and on demand) in a single
job, so `nips` is built once (hosted runners share no Nix store between jobs).
`.github/update-data.sh` loops over `data/*.json`: `nips generate <kind>`, and
if the snapshot changed, `nix flake check` (every check, `vm` included: hosted
x64 runners have KVM, which `cachix/install-nix-action` enables), then opens or
updates the PR on branch `update/<kind>`. A failing provider doesn't stop the
others but fails the run; a guard refusal needs a manual run with the
`--allow-*` flag.

`.github/workflows/check.yml` runs on every pull request, on pushes to `main`
and on demand: `devenv test`, which builds the devenv shell, runs every git hook
from `devenv.nix` on all files (formatters, linters, `nix flake check` with `vm`)
and then `enterTest` (`cargo test`).
The `devenv-lock-no-ref` hook fails if the staged `devenv.lock` pins the
`nips` (`git+file:.`) input to a branch: Nix writes `ref` when it locks a clean
tree and leaves it out on a dirty one, so the line comes and goes. Commit the
lock without it.
PRs opened with `GITHUB_TOKEN` trigger no `pull_request` workflows, so
`update-data.sh` dispatches `check.yml` on the update branch after pushing;
its status lands on the PR's commit, so it can be a required check.

Diffs over 100 prefixes are printed as counts. `snapshot::difference` uses sets:
snapshots hold tens of thousands of prefixes.

## Checks

`cargo test` for the CLI. `nix flake check` (`nix/checks.nix`) runs:

- `lib`: the evaluation tests in `nix/tests.nix`;
- `budget`: fails if any provider, group or preset has more than
  `nftablesSetBudget` (`nix/limits.nix`) prefixes in one family;
- `nftables`: `nft --check` under LKL on every provider, group and preset, one
  ruleset each (all in one transaction overflows LKL's netlink buffer);
- `nftables-canary`: under LKL, a set of exactly the budget must pass and one of
  twice the budget must still fail. It fails either way so the budget is revisited
  when nixpkgs moves the limit;
- `vm`: NixOS VM test (needs KVM). A server firewalled with `formats.nftables`
  through `networking.nftables` (so `checkRuleset` runs on real data, all of
  `cloudflare-egress` included) must admit a client in one set and drop it in
  another, over IPv4 and IPv6, and reload in under 5 s.

The LKL and VM checks are Linux only.

## nftables set sizes

Measured December 2026:

- Real kernel (NixOS VM, one interval set of spaced `/32`s): load time is
  linear, about 3.3 µs and 160 bytes per element; 1M elements load in 3.3 s and
  use 153 MiB. `nft list ruleset` grows much faster (39 s at 1M).
- LKL, which NixOS's `networking.nftables.checkRuleset` uses at build time:
  40,000 elements in one set pass in 158 ms; about 45,000 abort `nft` with a core
  dump. Very large rulesets across many sets fail with "No buffer space
  available".

Hence `nftablesSetBudget = 35000`: `formats.nftables.sets` warns above it, and
the `budget` check holds shipped sets to it. The largest shipped set is
`cloudflare-egress`'s IPv6 union, about 28k.
