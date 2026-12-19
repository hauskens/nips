# Named sets and accept rules for networking.nftables.
{ resolve }:
let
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
  # from a union legal in an interval set.
  sets =
    { name }:
    x:
    join "" (
      map (f: ''
        set ${ident name}_${f.suffix} {
          type ${f.type}
          flags interval
          auto-merge
          elements = {
            ${join ",\n    " f.elems}
          }
        }
      '') (present (resolve x))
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
