{
  dataDir ? ../data,
}:
let
  core = import ./core.nix;
  ranges = import ./ranges.nix { inherit core dataDir; };
  sets = import ./sets.nix { inherit core ranges presets; };
  presets = import ./presets.nix { inherit (sets) resolve; };
  formats = import ./formats { inherit (sets) resolve; };
in
{
  lib = sets // {
    inherit ranges presets formats;
  };
  inherit ranges presets;
}
