# The public combinators. Everything that takes a "set" accepts anything
# `resolve` understands:
#   - a range set
#   - "cloudflare", "github.hooks"  → data/ provider or provider group
#   - "trusted-proxies-cloudflare"  → a shipped preset
#   - "tag:cdn"                     → every provider/group tagged cdn
#   - "10.0.0.0/8"                  → a literal CIDR
#   - [ … ]                         → the union of the elements
{
  core,
  ranges,
  presets,
}:
let
  inherit (core) mk merge isRangeSet;

  lookup =
    name:
    let
      parts = builtins.match "([^.]+)\\.(.+)" name;
    in
    if parts != null then
      let
        provider = builtins.elemAt parts 0;
        group = builtins.elemAt parts 1;
      in
      ranges.${provider}.groups.${group} or (throw "nips: no group '${group}' in provider '${provider}'")
    else
      ranges.${name} or presets.${name}
        or (throw "nips: '${name}' is neither a provider in data/ nor a preset");

  # Every provider and group, flattened, for tag lookups.
  everything = builtins.concatLists (
    builtins.attrValues (builtins.mapAttrs (_: p: [ p ] ++ builtins.attrValues p.groups) ranges)
  );
in
rec {
  inherit mk;

  resolve =
    x:
    if isRangeSet x then
      x
    else if builtins.isList x then
      merge (map resolve x)
    else if builtins.isString x then
      let
        tag = builtins.match "tag:(.+)" x;
      in
      if tag != null then
        byTag (builtins.head tag)
      else if builtins.match ".*/.*" x != null then
        mk [ x ]
      else
        lookup x
    else
      throw "nips: cannot resolve a ${builtins.typeOf x} to a range set";

  union = xs: resolve xs;

  v4Only =
    x:
    let
      s = resolve x;
    in
    mk (s // { v6 = [ ]; });

  v6Only =
    x:
    let
      s = resolve x;
    in
    mk (s // { v4 = [ ]; });

  # Union of every provider and group carrying `tag`.
  byTag =
    tag: merge (builtins.filter (s: builtins.elem tag s.tags) everything) // { tags = [ tag ]; };

  # { <tag> = rangeSet; } over all tags in data/.
  tagged = builtins.listToAttrs (
    map (tag: {
      name = tag;
      value = byTag tag;
    }) (core.uniq (builtins.concatLists (map (s: s.tags) everything)))
  );
}
