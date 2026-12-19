# Shipped presets: named unions of data/ providers, groups and tags.
# Consumers build their own the same way: `nips.lib.union [ … ]`.
{ resolve }:
builtins.mapAttrs (_: resolve) {
  # Non-public addresses of the host and its networks.
  local = [
    "tag:private"
    "tag:loopback"
    "tag:link-local"
  ];

  # Who may set X-Forwarded-For / real IP when serving behind Cloudflare,
  # plus anything local (a proxy on the same host or LAN).
  trusted-proxies-cloudflare = [
    "cloudflare"
    "local"
  ];
}
