{
  description = "nips: published IP ranges as Nix data, with renderers for firewalls and proxies";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs =
    inputs:
    let
      nips = import ./nix { };
      forAllSystems = f: builtins.mapAttrs f inputs.nixpkgs.legacyPackages;
    in
    {
      # System-independent: usable without nixpkgs.
      inherit (nips) lib ranges presets;

      packages = forAllSystems (
        system: pkgs: {
          nips =
            let
              cargo = (pkgs.lib.importTOML ./Cargo.toml).package;
            in
            pkgs.rustPlatform.buildRustPackage {
              pname = cargo.name;
              inherit (cargo) version;

              src = pkgs.lib.fileset.toSource {
                root = ./.;
                fileset = pkgs.lib.fileset.unions [
                  ./Cargo.toml
                  ./Cargo.lock
                  ./src
                  ./tests
                ];
              };

              cargoLock.lockFile = ./Cargo.lock;

              nativeBuildInputs = [ pkgs.pkg-config ];
              buildInputs = [ pkgs.aws-lc ];

              meta.mainProgram = cargo.name;
            };

          default = inputs.self.packages.${system}.nips;
        }
      );

      checks = forAllSystems (
        _: pkgs: {
          lib =
            let
              failures = import ./nix/tests.nix { inherit nips; };
            in
            if failures == [ ] then
              pkgs.runCommand "nips-lib-tests" { } "touch $out"
            else
              throw "nips lib tests failed:\n${builtins.toJSON failures}";

          # Every provider, group and preset rendered as nft sets, checked by
          # nft itself (unprivileged, the way NixOS checks its rulesets).
          nftables =
            let
              inherit (nips.lib) formats;
              named =
                nips.presets
                // nips.ranges
                // builtins.listToAttrs (
                  builtins.concatLists (
                    pkgs.lib.mapAttrsToList (
                      provider: p:
                      pkgs.lib.mapAttrsToList (group: g: {
                        name = "${provider}.${group}";
                        value = g;
                      }) p.groups
                    ) nips.ranges
                  )
                );
            in
            pkgs.writeTextFile {
              name = "nips-nftables-check";
              text = ''
                table inet nips_check {
                ${pkgs.lib.concatStrings (
                  pkgs.lib.mapAttrsToList (name: s: formats.nftables.sets { inherit name; } s) named
                )}
                  chain input {
                    type filter hook input priority 0; policy accept;
                ${pkgs.lib.concatStrings (
                  pkgs.lib.mapAttrsToList (
                    name: s:
                    formats.nftables.accept {
                      inherit name;
                      ports = [ 443 ];
                    } s
                  ) named
                )}
                  }
                }
              '';
              checkPhase = ''
                LD_PRELOAD="${pkgs.libredirect}/lib/libredirect.so ${pkgs.lklWithFirewall.lib}/lib/liblkl-hijack.so" \
                  ${pkgs.nftables}/bin/nft --check --file $out
              '';
            };
        }
      );
    };
}
