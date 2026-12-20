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

              meta = {
                mainProgram = cargo.name;
                license = pkgs.lib.licenses.mpl20;
              };
            };

          default = inputs.self.packages.${system}.nips;
        }
      );

      checks = forAllSystems (_: pkgs: import ./nix/checks.nix { inherit pkgs nips; });
    };
}
