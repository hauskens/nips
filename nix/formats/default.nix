{ resolve, limits }:
let
  args = { inherit resolve limits; };
in
{
  # One CIDR per line, trailing newline. `pkgs.writeText "x" (lines s)` for a file.
  lines =
    x:
    let
      s = resolve x;
    in
    builtins.concatStringsSep "" (map (c: c + "\n") s.all);

  nftables = import ./nftables.nix args;
  iptables = import ./iptables.nix args;
}
// import ./proxies.nix args
