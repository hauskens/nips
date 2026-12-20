# Real-IP / trusted-proxy settings for reverse proxies.
{ resolve, ... }:
{
  nginx = {
    # `set_real_ip_from X;` lines; set real_ip_header yourself.
    realIp = x: builtins.concatStringsSep "" (map (c: "set_real_ip_from ${c};\n") (resolve x).all);
  };

  traefik = {
    # A plain list for entryPoints.<name>.forwardedHeaders.trustedIPs
    # (or proxyProtocol.trustedIPs) in services.traefik.staticConfigOptions.
    trustedIPs = x: (resolve x).all;
  };

  caddy = {
    # `trusted_proxies static …`, for the global `servers { }` block.
    trustedProxies = x: "trusted_proxies static ${builtins.concatStringsSep " " (resolve x).all}";
  };
}
