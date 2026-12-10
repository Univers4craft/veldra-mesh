#!/usr/bin/env bash
# Mesh end-to-end check (stage 3 of the test chain, see tools/chain/README.md).
#
# Starts several veldrad nodes in Docker containers on a private network cut
# off from the Internet, then checks what users rely on:
#   1. the nodes find each other (local network discovery, Iroh);
#   2. a listing published by node 1 reaches the other nodes;
#   3. a sealed private message goes from node 1 to node 2 and opens there;
#      a message in the public room reaches node 3;
#   4. node 3 downloads the torrent of the listing from the mesh, and the file
#      is identical to the original.
# Nothing reaches the real mesh: the test network has no route out (iptables
# DOCKER-USER rule, see lib.sh), so no test listing is ever published.
#
# Usage (Linux with Docker, root or docker group + sudo for iptables):
#   tools/chain/mesh.sh <folder with veldrad and veldra-e2e>
# Environment: NODES (default 3), and those of tools/chain/lib.sh.
BIN="${1:?folder with the veldrad and veldra-e2e binaries}"
NODES="${NODES:-3}"
# shellcheck source=tools/chain/lib.sh
. "$(dirname "$0")/lib.sh"
lab_up

# --- Node 1 shares a folder before the others start: their first catalogue
# pull (90 s after start) then picks up its listing.
start_node 1 --memory 512m
e2e 1 wait-ready 180
TITLE="Veldra E2E Film $RANDOM"
ITEM="Veldra.E2E.Film.2024.1080p.WEB"
SHARES="$(node_shares 1)"
mkdir -p "$SHARES/$ITEM"
head -c 6000000 /dev/urandom > "$SHARES/$ITEM/$ITEM.mkv"
SUM="$(sha256sum "$SHARES/$ITEM/$ITEM.mkv" | cut -d' ' -f1)"
chown -R 1000:1000 "$SHARES" 2>/dev/null || $SUDO chown -R 1000:1000 "$SHARES"
settings="$(e2e 1 api GET /v1/settings | jq -c --arg p "/partages/$ITEM" --arg t "$TITLE" \
    '.shares = [{path: $p, category: "film", title: $t, pseudo: "nodeone"}]')"
e2e 1 api PUT /v1/settings "$settings" >/dev/null
shared() { e2e 1 api GET /v1/shares | jq -e '.[0].status == "partage"'; }
if wait_for 300 shared; then
    ok "node1 shares the folder ($(e2e 1 api GET /v1/shares | jq -r '.[0].info_hash'))"
else
    fail "node1 did not finish preparing its share"; dump_logs; exit 1
fi

for n in $(seq 2 "$NODES"); do start_node "$n" --memory 512m; done
for n in $(seq 2 "$NODES"); do e2e "$n" wait-ready 180; done
log "$NODES nodes started"

# --- 1. Discovery.
want=$((NODES - 1))
for n in $(seq 1 "$NODES"); do
    found() { e2e "$n" api GET /v1/status | jq -e --argjson w "$want" '.peers >= $w'; }
    if wait_for 240 found; then
        ok "node$n sees $(e2e "$n" api GET /v1/status | jq -c '{peers, iroh_peers}')"
    else
        fail "node$n sees $(e2e "$n" api GET /v1/status | jq -c '{peers, iroh_peers}') (expected $want peers)"
    fi
done

# --- 2. Listing.
query="$(jq -nc --arg q "$TITLE" '{query: $q, sort: "recent", offset: 0, limit: 5}')"
LISTING=""
for n in $(seq 2 "$NODES"); do
    has_listing() { e2e "$n" api POST /v1/catalogue/search "$query" | jq -e '.total >= 1'; }
    if wait_for 720 has_listing; then
        ok "node$n received the listing \"$TITLE\""
        LISTING="$(e2e "$n" api POST /v1/catalogue/search "$query" | jq -r '.items[0].id')"
    else
        fail "node$n never received the listing"
    fi
done

# --- 3. Messages.
e2e 1 presence nodeone >/dev/null
KEY2="$(e2e 2 presence nodetwo)"
for n in $(seq 3 "$NODES"); do e2e "$n" presence "node$n" >/dev/null; done
TEXT="private e2e $RANDOM"
delivered() { e2e 2 inbox | jq -e --arg t "$TEXT" 'any(.[]; .text == $t)'; }
if e2e 1 send "$KEY2" nodeone "$TEXT" >/dev/null && wait_for 180 delivered; then
    ok "private message node1 -> node2 delivered and opened"
else
    fail "private message node1 -> node2 not delivered"
fi
ROOM_TEXT="room e2e $RANDOM"
in_room() { e2e "$NODES" api GET /v1/messagerie/salon/fr | jq -e --arg t "$ROOM_TEXT" 'any(.[]; .text == $t)'; }
if e2e 1 chat fr nodeone "$ROOM_TEXT" >/dev/null && wait_for 180 in_room; then
    ok "public room message node1 -> node$NODES received"
else
    fail "public room message node1 -> node$NODES not received"
fi

# --- 4. Torrent.
if [ -n "$LISTING" ]; then
    magnet="$(e2e "$NODES" api GET "/v1/catalogue/fiche/$LISTING" | jq -r .magnet)"
    e2e "$NODES" api POST /v1/torrents "$(jq -nc --arg m "$magnet" '{magnet: $m}')" >/dev/null
    finished() { e2e "$NODES" api GET /v1/torrents | jq -e '.[0].progress >= 1'; }
    if wait_for 600 finished; then
        got="$(docker exec "node$NODES" sh -c "find /telechargements -name '$ITEM.mkv' -exec sha256sum {} \;" | cut -d' ' -f1)"
        if [ "$got" = "$SUM" ]; then
            ok "node$NODES downloaded the torrent, identical file"
        else
            fail "node$NODES downloaded a different file ($got, expected $SUM)"
        fi
    else
        fail "node$NODES could not download the torrent ($(e2e "$NODES" api GET /v1/torrents | jq -c '[.[] | {state, progress}]'))"
    fi
else
    fail "no listing to download"
fi

# --- Report.
log "Memory: $(docker stats --no-stream --format '{{.Name}} {{.MemUsage}}' $(seq -f 'node%g' 1 "$NODES") | tr '\n' ' ')"
finish "Mesh end to end"
