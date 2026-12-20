# Evaluation tests: `nix flake check` (checks.<system>.lib) fails listing any
# case whose expr != expected. Golden strings use small hand-built sets so they
# do not change when data/ is updated.
{ nips }:
let
  l = nips.lib;
  f = l.formats;
  s = l.mk [
    "10.0.0.0/8"
    "192.168.0.0/16"
    "fd00::/8"
  ];
  v4only = l.mk [ "10.0.0.0/8" ];

  cases = {
    mk-splits-families = {
      expr = {
        inherit (s) v4 v6;
      };
      expected = {
        v4 = [
          "10.0.0.0/8"
          "192.168.0.0/16"
        ];
        v6 = [ "fd00::/8" ];
      };
    };
    union-dedupes-keeping-order = {
      expr =
        (l.union [
          "192.168.0.0/16"
          s
        ]).all;
      expected = [
        "192.168.0.0/16"
        "10.0.0.0/8"
        "fd00::/8"
      ];
    };
    v4Only = {
      expr = (l.v4Only s).v6;
      expected = [ ];
    };
    v6Only = {
      expr = (l.v6Only s).all;
      expected = [ "fd00::/8" ];
    };
    union-tags = {
      expr =
        (l.union [
          (l.mk { tags = [ "a" ]; })
          (l.mk {
            tags = [
              "b"
              "a"
            ];
          })
        ]).tags;
      expected = [
        "a"
        "b"
      ];
    };
    resolve-provider-by-name = {
      expr = (l.resolve "cloudflare").v4 == nips.ranges.cloudflare.v4 && nips.ranges.cloudflare.v4 != [ ];
      expected = true;
    };
    resolve-preset-by-name = {
      expr = (l.resolve "trusted-proxies-cloudflare") == nips.presets.trusted-proxies-cloudflare;
      expected = true;
    };
    data-has-meta = {
      expr = builtins.attrNames nips.ranges.cloudflare.meta;
      expected = [
        "source"
        "terms"
        "updated"
      ];
    };
    byTag-matches-tagged = {
      expr = builtins.all (t: (l.byTag t).all == l.tagged.${t}.all) (builtins.attrNames l.tagged);
      expected = true;
    };
    resolve-group = {
      expr = (l.resolve "special.rfc1918").v4;
      expected = [
        "10.0.0.0/8"
        "172.16.0.0/12"
        "192.168.0.0/16"
      ];
    };
    byTag-spans-groups-and-families = {
      expr = (l.byTag "private").all;
      expected = [
        "10.0.0.0/8"
        "172.16.0.0/12"
        "192.168.0.0/16"
        "fc00::/7"
      ];
    };
    byTag-provider-level = {
      expr = (l.resolve "tag:cdn").v4 == nips.ranges.cloudflare.v4;
      expected = true;
    };
    preset-composes-preset = {
      expr =
        let
          p = nips.presets.trusted-proxies-cloudflare;
        in
        builtins.all (c: builtins.elem c p.all) (nips.ranges.cloudflare.all ++ nips.presets.local.all)
        && builtins.elem "127.0.0.0/8" p.v4;
      expected = true;
    };
    country-tag-selects-country-group = {
      expr =
        (l.resolve "tag:country-no").all == nips.ranges.cloudflare-egress.groups.no.all
        && nips.ranges.cloudflare-egress.groups.no.all != [ ];
      expected = true;
    };
    country-group-comment-is-country-name = {
      expr = nips.ranges.cloudflare-egress.groups.no.meta.comment;
      expected = "Norway";
    };
    egress-is-not-a-trusted-proxy = {
      expr =
        builtins.elem "egress" nips.ranges.cloudflare-egress.tags
        && !(builtins.elem "proxy" nips.ranges.cloudflare-egress.tags)
        && !(builtins.any (c: builtins.elem c nips.presets.trusted-proxies-cloudflare.all) (
          builtins.genList (i: builtins.elemAt nips.ranges.cloudflare-egress.v4 i) 50
        ));
      expected = true;
    };
    group-comment-in-meta = {
      expr = nips.ranges.special.groups.rfc1918.meta.comment;
      expected = "Private-Use";
    };
    rfc-tag-selects-groups = {
      expr = (l.byTag "rfc1918").v4;
      expected = [
        "10.0.0.0/8"
        "172.16.0.0/12"
        "192.168.0.0/16"
      ];
    };
    non-global-covers-private = {
      expr = builtins.all (c: builtins.elem c (l.byTag "non-global").all) (l.byTag "private").all;
      expected = true;
    };
    presets-do-not-shadow-providers = {
      expr = builtins.filter (n: nips.ranges ? ${n}) (builtins.attrNames nips.presets);
      expected = [ ];
    };

    lines = {
      expr = f.lines s;
      expected = "10.0.0.0/8\n192.168.0.0/16\nfd00::/8\n";
    };
    nftables-sets = {
      expr = f.nftables.sets { name = "my-edge"; } s;
      expected = ''
        set my_edge_v4 {
          type ipv4_addr
          flags interval
          auto-merge
          elements = {
            10.0.0.0/8,
            192.168.0.0/16
          }
        }
        set my_edge_v6 {
          type ipv6_addr
          flags interval
          auto-merge
          elements = {
            fd00::/8
          }
        }
      '';
    };
    nftables-sets-skip-empty-family = {
      expr = f.nftables.sets { name = "x"; } v4only;
      expected = ''
        set x_v4 {
          type ipv4_addr
          flags interval
          auto-merge
          elements = {
            10.0.0.0/8
          }
        }
      '';
    };
    nftables-accept = {
      expr = f.nftables.accept {
        name = "my-edge";
        ports = [
          80
          443
        ];
      } s;
      expected = ''
        ip saddr @my_edge_v4 tcp dport { 80, 443 } accept
        ip6 saddr @my_edge_v6 tcp dport { 80, 443 } accept
      '';
    };
    nftables-accept-any-port = {
      expr = f.nftables.accept { name = "x"; } v4only;
      expected = "ip saddr @x_v4 accept\n";
    };
    iptables-accept-one-port = {
      expr = f.iptables.accept { ports = [ 443 ]; } s;
      expected = ''
        iptables -A nixos-fw -s 10.0.0.0/8 -p tcp --dport 443 -j nixos-fw-accept
        iptables -A nixos-fw -s 192.168.0.0/16 -p tcp --dport 443 -j nixos-fw-accept
        ip6tables -A nixos-fw -s fd00::/8 -p tcp --dport 443 -j nixos-fw-accept
      '';
    };
    iptables-accept-multiport = {
      expr = f.iptables.accept {
        ports = [
          80
          443
        ];
        proto = "udp";
      } v4only;
      expected = "iptables -A nixos-fw -s 10.0.0.0/8 -p udp -m multiport --dports 80,443 -j nixos-fw-accept\n";
    };
    iptables-cleanup = {
      expr = f.iptables.cleanup { ports = [ 443 ]; } v4only;
      expected = "iptables -D nixos-fw -s 10.0.0.0/8 -p tcp --dport 443 -j nixos-fw-accept 2>/dev/null || true\n";
    };
    nginx = {
      expr = f.nginx.realIp v4only;
      expected = "set_real_ip_from 10.0.0.0/8;\n";
    };
    traefik = {
      expr = f.traefik.trustedIPs s;
      expected = s.all;
    };
    caddy = {
      expr = f.caddy.trustedProxies s;
      expected = "trusted_proxies static 10.0.0.0/8 192.168.0.0/16 fd00::/8";
    };
  };
in
builtins.filter (c: c != null) (
  builtins.attrValues (
    builtins.mapAttrs (
      name: c:
      if c.expr == c.expected then
        null
      else
        {
          inherit name;
          inherit (c) expr expected;
        }
    ) cases
  )
)
