# Shell lines for networking.firewall.extraCommands / extraStopCommands.
# NixOS runs extraCommands before its final refuse rule, so appending (-A)
# to nixos-fw is enough.
{ resolve, ... }:
let
  join = builtins.concatStringsSep;
  rules =
    {
      action,
      ports ? [ ],
      proto ? "tcp",
      chain ? "nixos-fw",
      target ? "nixos-fw-accept",
    }:
    x:
    let
      s = resolve x;
      portMatch =
        if ports == [ ] then
          ""
        else if builtins.length ports == 1 then
          " -p ${proto} --dport ${toString (builtins.head ports)}"
        else
          " -p ${proto} -m multiport --dports ${join "," (map toString ports)}";
      line = cmd: cidr: "${cmd} ${action} ${chain} -s ${cidr}${portMatch} -j ${target}";
    in
    map (line "iptables") s.v4 ++ map (line "ip6tables") s.v6;
in
{
  # iptables/ip6tables -A … per prefix, picked by family.
  accept = opts: x: join "" (map (l: l + "\n") (rules (opts // { action = "-A"; }) x));

  # The matching deletes; harmless if the rules are already gone.
  cleanup =
    opts: x: join "" (map (l: l + " 2>/dev/null || true\n") (rules (opts // { action = "-D"; }) x));
}
