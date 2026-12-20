{
  dataDir ? ../data,
}:
let
  core = import ./core.nix;
  limits = import ./limits.nix;
  ranges = import ./ranges.nix { inherit core dataDir; };
  sets = import ./sets.nix { inherit core ranges presets; };
  presets = import ./presets.nix { inherit (sets) resolve; };
  formats = import ./formats {
    inherit (sets) resolve;
    inherit limits;
  };
in
{
  lib = sets // {
    inherit
      ranges
      presets
      formats
      limits
      ;
  };
  inherit ranges presets;
}
