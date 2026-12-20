# Named sets and accept rules for networking.nftables.
{ resolve, limits }:
let
  budget = limits.nftablesSetBudget;
  warn = builtins.warn or builtins.trace;
  # Evaluation warning for a set NixOS's build-time ruleset check may reject.
  checkSize =
    name: f:
    let
      n = builtins.length f.elems;
    in
    if n > budget then
      warn "nips: nftables set ${name}_${f.suffix} has ${toString n} elements (budget ${toString budget}); NixOS's networking.nftables.checkRuleset aborts near 45000 elements in one set. Split the set or set checkRuleset = false" f
    else
      f;
  ident = name: builtins.replaceStrings [ "-" "." ] [ "_" "_" ] name;
  families = s: [
    {
      suffix = "v4";
      type = "ipv4_addr";
      match = "ip";
      elems = s.v4;
    }
    {
      suffix = "v6";
      type = "ipv6_addr";
      match = "ip6";
      elems = s.v6;
    }
  ];
  present = s: builtins.filter (f: f.elems != [ ]) (families s);
  join = builtins.concatStringsSep;
in
{
  # set <name>_v4 { … } and set <name>_v6 { … }; an empty family is left out
  # (nft rejects `elements = { }`). auto-merge makes overlapping prefixes
  # from a union legal in an interval set. Warns when a set is larger than
  # `limits.nftablesSetBudget`.
  sets =
    { name }:
    x:
    join "" (
      map (
        f':
        let
          f = checkSize (ident name) f';
        in
        ''
          set ${ident name}_${f.suffix} {
            type ${f.type}
            flags interval
            auto-merge
            elements = {
              ${join ",\n    " f.elems}
            }
          }
        ''
      ) (present (resolve x))
    );

  # `ip saddr @<name>_v4 tcp dport { 443 } accept`, one line per present family.
  # Use together with `sets { inherit name; }` in the same table. ports = [ ]
  # accepts any port.
  accept =
    {
      name,
      ports ? [ ],
      proto ? "tcp",
    }:
    x:
    let
      dport = if ports == [ ] then "" else " ${proto} dport { ${join ", " (map toString ports)} }";
    in
    join "" (
      map (f: "${f.match} saddr @${ident name}_${f.suffix}${dport} accept\n") (present (resolve x))
    );
}
