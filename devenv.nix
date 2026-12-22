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

  # devenv tasks run --show-output nips:check [--input args="cloudflare --allow-large-change"]
  tasks =
    let
      nips = cmd: ''
        cd "$DEVENV_ROOT"
        # shellcheck disable=SC2046 # split args into words
        cargo run --quiet -- ${cmd} $(jq -r '.args // ""' <<<"''${DEVENV_TASK_INPUT:-{\}}")
      '';
    in
    {
      "nips:check".exec = nips "check";
      "nips:generate".exec = nips "generate";
    };

  enterTest = ''
    cargo test
  '';
}
