#!/usr/bin/env bash
# Torznab against a real Prowlarr (stage 6 of the test chain, see
# tools/chain/README.md).
#
# One veldrad (small catalogue built by fill_catalogue_for_load_check) and a
# Prowlarr container, both on the chain's private network. Through Prowlarr's
# own API, exactly what a user does in its interface:
#   1. "Generic Torznab" indexer pointed at the veldrad (URL + /api + key):
#      Prowlarr's connection test passes, and fails with a wrong key;
#   2. the indexer is saved and a search through Prowlarr returns the
#      catalogue's listings, with their magnet links.
#
# Usage: tools/chain/prowlarr.sh <folder with veldrad and veldra-e2e> <catalogue.sqlite3>
# PROWLARR_IMAGE (default lscr.io/linuxserver/prowlarr:latest).
BIN="${1:?folder with the veldrad and veldra-e2e binaries}"
DB="${2:?catalogue file built by fill_catalogue_for_load_check}"
PROWLARR_IMAGE="${PROWLARR_IMAGE:-lscr.io/linuxserver/prowlarr:latest}"
# shellcheck source=tools/chain/lib.sh
. "$(dirname "$0")/lib.sh"

docker pull -q "$PROWLARR_IMAGE" >/dev/null
lab_up
for f in "$DB" "$DB-wal" "$DB-shm"; do
    [ -e "$f" ] && cp "$f" "$(node_data 1)/catalogue.sqlite3${f#"$DB"}"
done
start_node 1
e2e 1 wait-ready 180
torznab="$(e2e 1 api GET /v1/torznab)"
KEY="$(echo "$torznab" | jq -r .key)"
URL="http://$(node_ip 1):47811/torznab"
log "Torznab: $URL (local network: $(echo "$torznab" | jq .lan))"

# Prowlarr with a known API key (its config file, written before its first start).
API_KEY="$(head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n')"
mkdir -p "$WORK/prowlarr"
cat > "$WORK/prowlarr/config.xml" <<EOF
<Config>
  <BindAddress>*</BindAddress>
  <Port>9696</Port>
  <ApiKey>$API_KEY</ApiKey>
  <AuthenticationMethod>External</AuthenticationMethod>
  <AuthenticationRequired>DisabledForLocalAddresses</AuthenticationRequired>
  <LogLevel>info</LogLevel>
  <UpdateMechanism>Docker</UpdateMechanism>
</Config>
EOF
chown -R 1000:1000 "$WORK/prowlarr" 2>/dev/null || $SUDO chown -R 1000:1000 "$WORK/prowlarr"
docker run -d --name prowlarr --network "$NET" --memory 800m -e PUID=1000 -e PGID=1000 \
    -e TZ=Etc/UTC -v "$WORK/prowlarr:/config" "$PROWLARR_IMAGE" >/dev/null
EXTRA_CONTAINERS+=(prowlarr)
P="http://$(container_ip prowlarr):9696/api/v1"
pr() { # method path [json]
    curl -sS --noproxy '*' -m 120 -X "$1" -H "X-Api-Key: $API_KEY" \
        -H 'Content-Type: application/json' ${3:+--data "$3"} -w '\n%{http_code}' "$P$2"
}
code() { tail -n 1; }
body() { sed '$d'; }
up() { [ "$(pr GET /system/status | code)" = 200 ]; }
if wait_for 240 up; then
    ok "Prowlarr $(pr GET /system/status | body | jq -r .version) started"
else
    fail "Prowlarr did not start"; docker logs --tail 40 prowlarr; finish "Torznab (Prowlarr)"
fi

# The "Generic Torznab" indexer, filled like a user would.
indexer() { # key
    pr GET /indexer/schema | body | jq --arg url "$URL" --arg key "$1" '
        first(.[] | select(.implementation == "Torznab"))
        | .name = "Veldra Mesh (test)" | .enable = true | .appProfileId = 1 | .priority = 25
        | .fields |= map(
            if .name == "baseUrl" then .value = $url
            elif .name == "apiPath" then .value = "/api"
            elif .name == "apiKey" then .value = $key
            else . end)'
}
good="$(indexer "$KEY")"
if [ -z "$good" ] || [ "$good" = null ]; then
    fail "no Generic Torznab in Prowlarr's indexer list"; finish "Torznab (Prowlarr)"
fi
r="$(pr POST /indexer/test "$good")"
if [ "$(echo "$r" | code)" = 200 ]; then
    ok "Prowlarr's indexer test passes"
else
    fail "Prowlarr's indexer test: HTTP $(echo "$r" | code) $(echo "$r" | body | head -c 400)"
fi
r="$(pr POST /indexer/test "$(indexer wrongkey)")"
if [ "$(echo "$r" | code)" = 200 ]; then
    fail "Prowlarr's indexer test passes with a wrong key"
else
    ok "wrong key refused (HTTP $(echo "$r" | code))"
fi

r="$(pr POST /indexer "$good")"
ID="$(echo "$r" | body | jq -r '.id? // empty' 2>/dev/null)"
if [ "$(echo "$r" | code)" = 201 ] || [ "$(echo "$r" | code)" = 200 ]; then
    ok "indexer saved (id $ID)"
    r="$(pr GET "/search?query=lumi%C3%A8re&type=search&indexerIds=$ID&limit=100")"
    n="$(echo "$r" | body | jq '[.[] | select((.title | ascii_downcase | contains("lumière")) and ((.magnetUrl // .downloadUrl // "") != ""))] | length')"
    if [ "$(echo "$r" | code)" = 200 ] && [ "${n:-0}" -ge 5 ]; then
        ok "search through Prowlarr: $n results with a link"
    else
        fail "search through Prowlarr: HTTP $(echo "$r" | code), ${n:-0} results ($(echo "$r" | body | head -c 300))"
    fi
else
    fail "indexer not saved: HTTP $(echo "$r" | code) $(echo "$r" | body | head -c 400)"
fi
finish "Torznab (Prowlarr)"
