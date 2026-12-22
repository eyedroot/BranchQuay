# Keep TLS end-to-end. Only loopback in this site's network namespace reaches the relay.
listen() {
    echo "listen 127.0.0.1:$1;"
    if grep -q ' lo$' /proc/net/if_inet6 2>/dev/null; then
        echo "listen [::1]:$1;"
    fi
}
{
    if [ -f /usr/lib/nginx/modules/ngx_stream_module.so ]; then
        echo "load_module /usr/lib/nginx/modules/ngx_stream_module.so;"
    fi
    echo "
          pid /tmp/nginx.pid;
          error_log stderr warn;
          events { worker_connections 256; }
          stream { server {"
    listen 443
    if [ "$2" != 443 ]; then listen "$2"; fi
    echo "proxy_connect_timeout 5s;
          proxy_pass host.docker.internal:$1;
          } }"
} >/tmp/gateway.conf
nc -z -w 4 host.docker.internal "$1"
nginx -c /tmp/gateway.conf -e stderr
echo ready
# Docker closes stdin when BranchQuay releases the site or exits.
read -r _ || :
