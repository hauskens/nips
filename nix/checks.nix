# `nix flake check`: library tests, size budget, nft validation, the LKL
# canary for the budget, and a NixOS VM test of the nftables renderer.
{ pkgs, nips }:
let
  inherit (pkgs) lib;
  inherit (nips.lib) formats limits;
  budget = limits.nftablesSetBudget;

  # Every provider, group and preset, by the name a consumer would use.
  named =
    nips.presets
    // nips.ranges
    // builtins.listToAttrs (
      lib.concatLists (
        lib.mapAttrsToList (
          provider: p:
          lib.mapAttrsToList (group: g: {
            name = "${provider}.${group}";
            value = g;
          }) p.groups
        ) nips.ranges
      )
    );

  # nft under LKL, unprivileged: how NixOS's networking.nftables.checkRuleset
  # validates rulesets at build time.
  nftCheck = ''
    LD_PRELOAD="${pkgs.libredirect}/lib/libredirect.so ${pkgs.lklWithFirewall.lib}/lib/liblkl-hijack.so" \
      ${pkgs.nftables}/bin/nft --check --file'';

  ruleset =
    name: s:
    pkgs.writeText "nft-${name}" ''
      table inet nips_check {
      ${formats.nftables.sets { inherit name; } s}
        chain input {
          type filter hook input priority 0; policy accept;
      ${formats.nftables.accept {
        inherit name;
        ports = [ 443 ];
      } s}
        }
      }
    '';
in
{
  lib =
    let
      failures = import ./tests.nix { inherit nips; };
    in
    if failures == [ ] then
      pkgs.runCommand "nips-lib-tests" { } "touch $out"
    else
      throw "nips lib tests failed:\n${builtins.toJSON failures}";

  # No shipped set may exceed the budget in either family, so every one of
  # them renders into a ruleset NixOS will accept.
  budget =
    let
      over = lib.concatLists (
        lib.mapAttrsToList (
          name: s:
          map (fam: "${name} (${fam}): ${toString (builtins.length s.${fam})}") (
            builtins.filter (fam: builtins.length s.${fam} > budget) [
              "v4"
              "v6"
            ]
          )
        ) named
      );
    in
    if over == [ ] then
      pkgs.runCommand "nips-budget" { } "touch $out"
    else
      throw "nips: sets over the nftables budget of ${toString budget} elements (limits.nix):\n  ${lib.concatStringsSep "\n  " over}";
}
// lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
  # Every provider, group and preset rendered as nft sets and checked by nft.
  # One ruleset per set: LKL's netlink buffer cannot take all of them
  # (100k+ elements with cloudflare-egress) in one transaction.
  nftables =
    let
      rulesets = pkgs.linkFarm "nips-nftables-rulesets" (
        lib.mapAttrsToList (name: s: {
          name = "${name}.nft";
          path = ruleset name s;
        }) named
      );
    in
    pkgs.runCommand "nips-nftables-check" { } ''
      for f in ${rulesets}/*.nft; do
        ${nftCheck} "$f" || { echo "nft rejected $(basename "$f")"; exit 1; }
      done
      touch $out
    '';

  # Keeps limits.nix honest against the nixpkgs LKL: a set of exactly the
  # budget must pass, and one of twice the budget must still fail. If it
  # starts passing, the limit moved up and the budget can be raised.
  nftables-canary =
    let
      gen = pkgs.writeShellScript "gen" ''
        # $1 distinct /32s spaced by 2, so auto-merge cannot join them.
        echo "table inet t {"
        echo "  set s {"
        echo "    type ipv4_addr"
        echo "    flags interval"
        echo "    auto-merge"
        echo "    elements = {"
        ${pkgs.gawk}/bin/awk -v n=$1 'BEGIN { for (i = 0; i < n; i++) { x = i * 2; printf "      %d.%d.%d.%d,\n", 10 + int(x / 16777216), int(x / 65536) % 256, int(x / 256) % 256, x % 256 } }'
        echo "    }"
        echo "  }"
        echo "  chain c { type filter hook input priority 0; policy accept; ip saddr @s drop; }"
        echo "}"
      '';
      over = budget * 2;
    in
    pkgs.runCommand "nips-nftables-canary" { } ''
      ${gen} ${toString budget} > at.nft
      ${nftCheck} at.nft || {
        echo "LKL rejected a set of ${toString budget} elements: lower nftablesSetBudget in nix/limits.nix"
        exit 1
      }
      ${gen} ${toString over} > over.nft
      if (${nftCheck} over.nft) >/dev/null 2>&1; then
        echo "LKL now accepts a set of ${toString over} elements: consider raising nftablesSetBudget in nix/limits.nix"
        exit 1
      fi
      touch $out
    '';

  # End to end on a real kernel: a NixOS server firewalled with the renderer
  # (built through networking.nftables, so checkRuleset runs on real data),
  # and a client that one set admits and another does not, over both families.
  vm = pkgs.testers.runNixOSTest {
    name = "nips-nftables";

    nodes.client.environment.systemPackages = [ pkgs.curl ];

    nodes.server =
      { nodes, ... }:
      let
        client = nodes.client.networking;
        allowed = nips.lib.mk [
          "${client.primaryIPAddress}/32"
          "${client.primaryIPv6Address}/128"
        ];
        listen = port: {
          wantedBy = [ "multi-user.target" ];
          serviceConfig.ExecStart = "${pkgs.python3}/bin/python3 -m http.server --bind :: --directory /var/empty ${toString port}";
        };
      in
      {
        networking = {
          firewall.enable = false;
          nftables.enable = true;
          nftables.tables.nips = {
            family = "inet";
            content = ''
              ${formats.nftables.sets { name = "allowed"; } allowed}
              ${formats.nftables.sets { name = "cloudflare"; } "cloudflare"}
              ${formats.nftables.sets { name = "egress"; } "cloudflare-egress"}
              chain input {
                type filter hook input priority 0; policy drop;
                ct state established,related accept
                iif lo accept
                meta l4proto { icmp, ipv6-icmp } accept
                ip saddr @egress_v4 drop
                ip6 saddr @egress_v6 drop
              ${formats.nftables.accept {
                name = "allowed";
                ports = [ 8080 ];
              } allowed}
              ${formats.nftables.accept {
                name = "cloudflare";
                ports = [ 8081 ];
              } "cloudflare"}
              }
            '';
          };
        };
        systemd.services.listen-8080 = listen 8080;
        systemd.services.listen-8081 = listen 8081;
      };

    testScript =
      { nodes, ... }:
      let
        v4 = nodes.server.networking.primaryIPAddress;
        v6 = nodes.server.networking.primaryIPv6Address;
      in
      ''
        import time

        start_all()
        server.wait_for_unit("nftables.service")
        server.wait_for_open_port(8080)
        server.wait_for_open_port(8081)
        client.wait_for_unit("multi-user.target")

        get = "curl -sf --max-time 5 -g -o /dev/null"
        with subtest("a set containing the client admits it, over v4 and v6"):
            client.succeed(f"{get} http://${v4}:8080/")
            client.succeed(f"{get} http://[${v6}]:8080/")

        with subtest("a set without the client does not, over v4 and v6"):
            client.fail(f"{get} http://${v4}:8081/")
            client.fail(f"{get} http://[${v6}]:8081/")

        with subtest("the largest shipped provider loads and reloads quickly"):
            server.succeed("nft list set inet nips egress_v6 > /dev/null")
            t = time.monotonic()
            server.succeed("systemctl restart nftables.service")
            took = time.monotonic() - t
            print(f"nftables reload with cloudflare-egress: {took:.2f}s")
            assert took < 5, f"nftables reload took {took:.2f}s"
            client.succeed(f"{get} http://${v4}:8080/")
      '';
  };
}
