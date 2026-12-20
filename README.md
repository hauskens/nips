# nips

Nixified IPs: a Nix flake of published IP ranges for different providers, ready
to use in firewalls, reverse proxies and other network configuration. The data
in `data/` is kept up to date automatically from each provider's own source.
The intention is to have this updated automatically with CI/CD.


## AI/LLM disclosure
Most of the code in this project is generated using an LLM, and i do not claim to have fully read or understood it all.
To give you some comfort, i will tell you a bit about me and what i have focused on when creating this project.

I moslty work with devops and have some basic experience with rust, and i have used nix for ~4 years.
When generating rust code, i have focused on:
- following the [New Type Idiom](https://doc.rust-lang.org/rust-by-example/generics/new_types.html) to ensure we have good and strict types on the data
- have a cli that can check the current data
- tests in cli, and also integration tests with [Nixos VM tests](https://nix.dev/tutorials/nixos/integration-testing-using-virtual-machines.html)
- dogfooding this project in my own nixos configuration
- `data` folder is generated from cli, no manual edits
- if a providers data changes drastically or groups in the provider data is removed, it should require manual intervention to ensure stability of the dataset
- stability and trust is important


## Licensing
The code (the `nips` CLI and the Nix library) is licensed under the
[Mozilla Public License 2.0](LICENSE). Importing the library into your own
configuration places no obligations on that configuration; modified versions
of nips's own files must stay under MPL-2.0 when distributed.

The generated data in `data/` is not covered by this licence: it belongs to
the upstream providers and stays under their terms, recorded in each file's
`terms` field. See [`data/NOTICE`](data/NOTICE).

## Providers

| Provider | What it is |
|---|---|
| `cloudflare` | Cloudflare's CDN edge ranges, the addresses your origin sees requests from. Tagged `cdn`, `proxy`. |
| `cloudflare-egress` | Where Cloudflare's egress traffic (WARP and others) leaves from, grouped by country. **Not** the CDN edge: never trust it as a proxy. Tagged `egress`. |
| `special` | IANA special-purpose blocks: private, loopback, link-local, documentation, multicast and more, as groups. |

`special` as a whole includes globally reachable anycast blocks, so pick a group
or a tag rather than using `special` itself.

`cloudflare-egress` has one group per country, named by its ISO 3166-1 code
(`no`) and tagged `country-no`. Countries come and go with the feed, so select
them by tag (`"tag:country-no"`, empty if absent) rather than by group
(`"cloudflare-egress.no"`, an error if absent).

Each provider's `meta` gives its `source`, `terms` and when it was last `updated`.

## Range sets

Every provider, group, preset and selection is a **range set**:
`{ v4; v6; all; tags; meta; }`.

```nix
nips.ranges.cloudflare.v4             # [ "103.21.244.0/22" … ]
nips.ranges.cloudflare.all            # v4 ++ v6
nips.ranges.special.groups.rfc1918.v4
nips.ranges.cloudflare.meta           # { source; terms; updated; }
```

## Selecting and combining: `nips.lib`

Any function that takes a set also accepts these references:

| Reference | Meaning |
|---|---|
| `"cloudflare"` | a provider |
| `"special.rfc1918"` | a provider's group |
| `"tag:private"` | every provider/group with that tag |
| `"local"` | a shipped preset |
| `"10.0.0.0/8"` | a literal CIDR |
| `[ … ]` | union of the above |
| a range set | itself |

```nix
nips.lib.union [ "cloudflare" "special.rfc1918" "192.0.2.0/24" ]
nips.lib.v4Only "cloudflare"
nips.lib.byTag "cdn"
nips.lib.tagged                       # { cdn = …; private = …; … }
nips.lib.mk [ "10.0.0.0/8" "fd00::/8" ]
```

Tags: `cdn`, `proxy`, `egress`, `country-xx`, `private`, `cgnat`, `loopback`,
`link-local`, `documentation`, `multicast`, `non-global`, `reserved-by-protocol`,
and `rfcNNNN` for each RFC a `special` group cites. List them with
`nix eval github:hauskens/nips#lib.tagged --apply builtins.attrNames`.

### Presets

- `local`: private, loopback and link-local
- `trusted-proxies-cloudflare`: Cloudflare plus `local`

## Rendering: `nips.lib.formats`

```nix
  # iptables (NixOS firewall)
  networking.firewall.extraCommands = n.formats.iptables.accept { ports = [ 443 ]; } "cloudflare";
  networking.firewall.extraStopCommands = n.formats.iptables.cleanup { ports = [ 443 ]; } "cloudflare";

  # reverse proxies
  services.nginx.commonHttpConfig = n.formats.nginx.realIp "cloudflare" + "real_ip_header CF-Connecting-IP;\n";
  services.traefik.staticConfigOptions.entryPoints.websecure.forwardedHeaders.trustedIPs =
    n.formats.traefik.trustedIPs "trusted-proxies-cloudflare";
```
