# Adding a provider

A provider is one upstream list of IP ranges, fetched by `nips` and stored as
`data/<kind>.json`. Work through the steps in order: the first two decide
whether the provider can be added at all, before any code is written.

## 1. Find the source

The data must come from a list the provider itself publishes. Never collect
ranges by hand, from third-party aggregators, from BGP/ASN lookups or from
blog posts, and never hardcode ranges in the CLI or in Nix.

Look for, and write down:

- **The URL(s).** Prefer HTTPS on the provider's own domain (or one its docs
  link to), with a stable path. Note any redirect or a variant that 404s (IANA's
  IPv6 address space is `ipv6-address-space-1.csv`; the name without `-1` is
  not).
- **The page that documents it.** It says what the ranges are for, and is
  usually where the terms are.
- **The format.** Plain CIDR lines (`Format::Lines`), an RFC 8805 geofeed
  (`Format::Geofeed`), IANA CSV, or something new (JSON, another CSV, …).
  Fetch a copy and look at it: comments, headers, blank lines, host bits set,
  duplicates, both families in one file or one file per family.
- **What the ranges mean.** Where the provider's traffic comes *from* (CDN
  edge, webhooks, monitoring), where its users' traffic leaves (egress/VPN),
  or address space with a meaning (special-purpose). This decides the tags
  and whether the ranges may ever be trusted as proxies (step 3).
- **Groups.** Does the upstream split the list (by service, region, country)?
  Are the group names stable, or do they come and go with the data?
- **Size.** Count the prefixes per family. Any one provider, group or preset
  must stay under `nftablesSetBudget` (35,000 per family, `nix/limits.nix`).
  A large feed of small adjacent prefixes may fit once aggregated.
- **How often it changes.** Updates run daily; a feed that churns heavily will
  produce a PR every day.

If there is no list published by the provider, stop here.

## 2. Check the licensing

The data in `data/` is not ours: it stays under the publisher's terms, recorded
in the provider's `terms` field and pointed to by `data/NOTICE`. Find out what
those terms are before writing code.

1. Look on the documentation page, in the file itself (header comments), in
   the provider's terms of service / API terms, and for a licence on any
   repository the list is published from.
2. Decide:
   - **Explicit licence or published for this use** (e.g. "for allowlisting"):
     fine. Quote or summarise it in `terms` with the URL.
   - **No explicit licence**, but published publicly for anyone to consume:
     acceptable, but `terms` must say so plainly ("no explicit license") with
     the URL. See `CloudflareEgress`.
   - **Redistribution forbidden**, login or API key required, or terms that
     would bind people who import the flake: do not add the provider.
3. `terms` is at most 2,000 characters (`model::Terms`). Keep it to one or two
   sentences: who publishes it, on what terms, and the URL to check.

Put the findings (URL, format, size, terms) in the PR description so the
reviewer can check them.

## 3. Design the provider

Decide these before implementing, as consumers will reference them:

- **Name.** The `ProviderKind` variant, serialized kebab-case: it becomes the
  CLI argument, `data/<kind>.json` and `nips.ranges.<kind>`. Name it after the
  provider and, if needed, what the list is (`cloudflare`, `cloudflare-egress`).
  A different kind of list from the same provider is a separate provider.
- **Tags.** Provider-wide tags from `tags()`, per-group from `group_tags()`.
  Tags are lowercase letters, digits and `-`. Reuse existing ones where they
  mean the same (`cdn`, `proxy`, `egress`, `country-xx`, …).
  Only tag `proxy` for addresses that really are a reverse proxy in front of
  the user's server: anything tagged `proxy` may end up trusted to set
  `X-Forwarded-For`. Egress, VPN and user addresses are never `proxy`.
- **Group names.** Short, lowercase, stable. If upstream names may change,
  map the well-known ones to fixed names (as `special` does) so references
  survive renames. If groups appear and disappear with the data, set
  `volatile_groups()` and tell users to select them by tag.
- **Aggregation.** Set `aggregate()` for large feeds of small prefixes; leave
  it off for curated lists so they keep the prefixes upstream wrote.
- **Presets.** If the provider is a proxy, consider a
  `trusted-proxies-<kind>` preset in `nix/presets.nix`.

## 4. Implement

1. Add the `ProviderKind` variant in `src/model.rs`, with a doc comment saying
   what the list is (and what it is not, if it could be mistaken). The match in
   `ProviderKind::upstream` (`src/upstream.rs`) won't compile until it has an arm.
2. Add a type implementing `Upstream` in `src/upstream.rs`: `sources`
   (URL + `Format` each), `terms`, and the tags/groups/aggregation from step 3.
3. **New format only:** add a `Format` variant in `src/parse.rs` and a module
   like `src/iana.rs` or `src/geofeed.rs`, returning `Grouped` (`""` is the
   ungrouped union). Reject anything unexpected (bad prefix, unknown code,
   duplicate, missing section) rather than skipping it: a refused update is
   better than silently wrong data.
4. Add a trimmed copy of the real upstream file to `tests/fixtures/` and
   Rust tests that parse it, including the cases that must be rejected. If you
   add `group_tags()` for named groups, test that the fixture produces those
   groups (see `curated_groups_exist_in_the_iana_fixtures`).
5. `cargo test`.

## 5. Generate the data

```sh
nips check <kind>     # fetch and parse, write nothing
nips generate <kind>  # write data/<kind>.json
git add data/<kind>.json
```

Nix only sees tracked files: a missing-file error from `nix build` or
`nix flake check` usually means the new file isn't `git add`ed yet.

Look over the generated file: prefix counts per family, group names and tags,
`terms`. Do not edit it by hand; change the code and regenerate.

## 6. Nix and docs

1. Add a case to `nix/tests.nix` (e.g. that the provider resolves, carries its
   tags, and a group or tag selects what it should). Use Norway (`NO`, `no`,
   `country-no`) when an example country is needed.
2. If the provider is large or special, consider adding it to the `vm` check in
   `nix/checks.nix`. The other checks pick up every provider automatically.
3. Add a row to the Providers table in `README.md`, plus a note if it has
   groups or must not be trusted as a proxy.
4. Add a paragraph on the source to "Data sources" in `AGENTS.md`: URL,
   format, how rows map to groups, anything surprising found in step 1.
5. If the publisher isn't covered by the list in `data/NOTICE`, nothing needs
   changing there (it says "and others"), but check it still reads true.

## 7. Check and open the PR

```sh
cargo test
nix flake check
```

The `check` workflow runs the same on the PR (the `vm` test included), and must
pass before merging. Nothing else is needed in CI: `.github/update-data.sh`
updates every `data/*.json`, so the new provider is refreshed daily once merged.

PR checklist:

- [ ] Source is published by the provider itself; URL(s) and docs page in the PR
- [ ] Licence checked; `terms` states it honestly, including "no explicit license"
- [ ] Size fits `nftablesSetBudget` per family (aggregated if needed)
- [ ] Not tagged `proxy` unless it really is a reverse proxy
- [ ] Fixture from the real upstream, with parser tests
- [ ] `data/<kind>.json` generated by `nips` and `git add`ed
- [ ] `nix/tests.nix` case, README table row, AGENTS.md data source
- [ ] `cargo test` and `nix flake check` pass
