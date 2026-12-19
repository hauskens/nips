rec {
  isV6 = cidr: builtins.match ".*:.*" cidr != null;
  # Drop duplicates, keeping the first occurrence (O(n log n)).
  uniq =
    list:
    map (x: x.key) (
      builtins.genericClosure {
        startSet = map (key: { inherit key; }) list;
        operator = _: [ ];
      }
    );

  isRangeSet = x: builtins.isAttrs x && x ? v4 && x ? v6;

  # mk { v4 ? []; v6 ? []; tags ? []; meta ? {}; }, or mk [ "10.0.0.0/8" "::1/128" ].
  mk =
    arg:
    if builtins.isList arg then
      mk {
        v4 = builtins.filter (c: !isV6 c) arg;
        v6 = builtins.filter isV6 arg;
      }
    else
      let
        v4 = uniq (arg.v4 or [ ]);
        v6 = uniq (arg.v6 or [ ]);
      in
      {
        inherit v4 v6;
        all = v4 ++ v6;
        tags = uniq (arg.tags or [ ]);
        meta = arg.meta or { };
      };

  # Merge range sets (already resolved). Order: first set's prefixes first.
  merge =
    sets:
    mk {
      v4 = builtins.concatLists (map (s: s.v4) sets);
      v6 = builtins.concatLists (map (s: s.v6) sets);
      tags = builtins.concatLists (map (s: s.tags or [ ]) sets);
    };
}
