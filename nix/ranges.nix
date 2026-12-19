# data/*.json → { <provider> = rangeSet // { groups.<group> = rangeSet; }; }
{ core, dataDir }:
let
  files = builtins.filter (n: builtins.match ".*\\.json" n != null) (
    builtins.attrNames (builtins.readDir dataDir)
  );

  load =
    file:
    let
      j = builtins.fromJSON (builtins.readFile (dataDir + "/${file}"));
      meta = {
        inherit (j) source terms updated;
      };
      fromJson =
        x:
        core.mk {
          inherit (x) v4 v6;
          tags = x.tags or [ ];
          # Groups may carry a comment (e.g. the IANA name).
          meta = meta // (if x ? comment then { inherit (x) comment; } else { });
        };
    in
    fromJson j // { groups = builtins.mapAttrs (_: fromJson) (j.groups or { }); };
in
builtins.listToAttrs (
  map (file: {
    name = builtins.head (builtins.match "(.*)\\.json" file);
    value = load file;
  }) files
)
