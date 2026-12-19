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
    # Poking at the upstream sources by hand, and saving test fixtures:
    #   curl -s https://api.github.com/meta | jq 'keys'
    curl
    jq
    cargo-nextest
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
