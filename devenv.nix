{ pkgs, ... }:
{
  languages.rust = {
    enable = true;
    # Pinned via rust-overlay (devenv.yaml); `devenv update` moves it forward.
    channel = "stable";
    components = [
      "rustc"
      "cargo"
      "clippy"
      "rustfmt"
      "rust-analyzer"
      "rust-src"
    ];
  };

  languages.nix.enable = true;

  packages = with pkgs; [
    just
    curl
    jq
    cargo-nextest
    cargo-release
  ];

  git-hooks.package = pkgs.pre-commit;

  git-hooks.hooks = {
    rustfmt.enable = true;
    clippy = {
      enable = true;
      settings.denyWarnings = true;
    };
    nixfmt.enable = true;
    shellcheck.enable = true;
    shfmt.enable = true;
    actionlint.enable = true;
    deadnix.enable = true;
    statix.enable = true;
    check-merge-conflicts.enable = true;
    check-toml.enable = true;
    check-yaml.enable = true;
    flake-check = {
      enable = true;
      name = "nix flake check";
      entry = "nix flake check";
      files = "\\.(nix|lock|json|rs|toml)$";
      pass_filenames = false;
    };
  };

  enterTest = ''
    cargo test
  '';
}
