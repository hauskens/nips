# nips

Published IP ranges (Cloudflare, special-purpose ranges, …) as plain Nix data,
plus renderers for firewalls and reverse proxies. A Rust CLI keeps `data/`
up to date; consumers never fetch anything themselves.

```nix
inputs.nips.url = "github:hauskens/nips";
```

Everything below lives at the top level of the flake (no `system`, no nixpkgs needed).

## Data

Every range lives in `data/<provider>.json`, written by `nips generate`.

`special` comes from the IANA IPv4/IPv6 Special-Purpose Address Registries
(fetched as CSV), plus multicast from `src/special.txt`. Each registry row
lands in a group:

- well-known blocks get stable names: `rfc1918`, `ula`, `cgnat`, `loopback`,
  `link-local`, `documentation`, `multicast`;
- everything else gets its slugified IANA name (`benchmarking`, `as112-v4`, …),
  so new IANA entries show up automatically, as a new group in the update PR;
- `non-global` (Globally Reachable = False) and `reserved-by-protocol` are
  derived from the registry's flag columns.

Every group is tagged with the RFCs it cites (`rfc1918`, `rfc6598`, …), and its
IANA name is kept as `comment` (`meta.comment` in Nix). `special` as a whole
includes globally reachable anycast blocks (AS112, AMT, …), so select a group
or a tag rather than using `special` itself.

```nix
nips.ranges.cloudflare.v4             # [ "103.21.244.0/22" … ]
nips.ranges.cloudflare.all            # v4 ++ v6
nips.ranges.special.groups.rfc1918.v4
nips.ranges.cloudflare.meta           # { source; terms; updated; }
```

Every provider, group, preset and selection is a **range set**:
`{ v4; v6; all; tags; meta; }`.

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

Tags today: `cdn`, `proxy`, `private`, `cgnat`, `loopback`, `link-local`,
`documentation`, `multicast`, `non-global`, `reserved-by-protocol`, and one
`rfcNNNN` per cited RFC.
List them with `nix eval github:hauskens/nips#lib.tagged --apply builtins.attrNames`.

### Presets

`nips.presets.<name>` holds named unions (`nix/presets.nix`):

- `local`: private, loopback and link-local
- `trusted-proxies-cloudflare`: Cloudflare plus `local`

Your own presets are just `let edge = nips.lib.union [ … ]; in …`.

## Rendering: `nips.lib.formats`

```nix
let n = inputs.nips.lib; edge = n.union [ "cloudflare" "special.rfc1918" ]; in {
  # nftables: named sets (interval + auto-merge) and matching accept rules
  networking.nftables.tables.edge = {
    family = "inet";
    content = n.formats.nftables.sets { name = "edge"; } edge + ''
      chain input {
        type filter hook input priority 0; policy accept;
        ${n.formats.nftables.accept { name = "edge"; ports = [ 443 ]; } edge}
      }
    '';
  };

  # iptables (NixOS firewall without nftables)
  networking.firewall.extraCommands = n.formats.iptables.accept { ports = [ 443 ]; } "cloudflare";
  networking.firewall.extraStopCommands = n.formats.iptables.cleanup { ports = [ 443 ]; } "cloudflare";

  # reverse proxies
  services.nginx.commonHttpConfig = n.formats.nginx.realIp "cloudflare" + "real_ip_header CF-Connecting-IP;\n";
  services.traefik.staticConfigOptions.entryPoints.websecure.forwardedHeaders.trustedIPs =
    n.formats.traefik.trustedIPs "trusted-proxies-cloudflare";
  # Caddy global options: servers { ${n.formats.caddy.trustedProxies "cloudflare"} }
}
```

`n.formats.lines set` gives one CIDR per line. Combine it with `pkgs.writeText` for tools that read a file.

## Updating the data

```sh
nips check      # fetch and compare, write nothing (exit 1 if something differs)
nips generate   # write new/changed snapshots; unchanged ones are left alone
```

Both refuse when a group would disappear, because consumers reference groups
by name. Pass `--allow-group-removal` once you've decided that's fine.

`nix flake check` runs the library tests (`nix/tests.nix`) and has `nft --check`
validate every provider, group and preset.
