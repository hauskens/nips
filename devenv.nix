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
    # Nix records the current branch as `ref` when it locks `git+file:.` on a
    # clean tree; committed, it pins the lock to a branch other checkouts lack.
    # Reads the staged lock, because devenv rewrites the working copy on start.
    devenv-lock-no-ref = {
      enable = true;
      name = "devenv.lock has no branch ref";
      entry = toString (
        pkgs.writeShellScript "devenv-lock-no-ref" ''
          refs=$(git show :devenv.lock | ${pkgs.jq}/bin/jq -r '
            .nodes | to_entries[]
            | select(.value.locked.type == "git" and (.value.locked.url | startswith("file:")))
            | select(.value.locked.ref != null)
            | "\(.key): \(.value.locked.ref)"')
          if [ -n "$refs" ]; then
            echo "devenv.lock pins local git inputs to a branch:"
            echo "$refs"
            echo "Remove the \"ref\" line(s), then git add devenv.lock."
            exit 1
          fi
        ''
      );
      files = "^devenv\\.lock$";
      pass_filenames = false;
    };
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
