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

  git-hooks.hooks = {
    rustfmt.enable = true;
    clippy = {
      enable = true;
      settings.denyWarnings = true;
    };
    nixfmt.enable = true;
  };

  enterTest = ''
    cargo test
  '';
}
