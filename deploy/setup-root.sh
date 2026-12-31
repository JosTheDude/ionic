#!/usr/bin/env bash
# One-time root setup for ionic.barnav.pizza on lioness: the app folder, a
# certificate and the nginx site. Safe to run again.
# Undo: remove the two links in sites-enabled, reload nginx, and run
# `certbot delete --cert-name ionic.barnav.pizza`.
set -euo pipefail
[ "$(id -u)" = 0 ] || { echo "run as root" >&2; exit 1; }
here=$(cd "$(dirname "$0")" && pwd)
site=ionic.barnav.pizza

install -d -o lioness -g lioness -m 700 /opt/apps/ionic

put() { install -o root -g root -m 644 "$here/nginx/$1" "/etc/nginx/sites-available/$1"; ln -sfn "../sites-available/$1" "/etc/nginx/sites-enabled/$1"; }
put ionic-http.conf
nginx -t && systemctl reload nginx
if [ ! -e "/etc/letsencrypt/live/$site/fullchain.pem" ]; then
  certbot certonly --webroot -w /var/www/letsencrypt -d "$site" --key-type ecdsa --non-interactive --agree-tos
fi
put ionic.conf
# Never leave a config that nginx refuses: it would break the other sites at the next restart.
nginx -t || { rm -f /etc/nginx/sites-enabled/ionic.conf; echo "nginx refused the site, so it was unlinked" >&2; exit 1; }
systemctl reload nginx
echo "ready: $site"
