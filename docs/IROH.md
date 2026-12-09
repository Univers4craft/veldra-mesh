# Iroh: the social layer of Veldra Mesh

Presence, chat, private messages, listings, supplements, suggested sources, Shop,
letters to the creator and peer-to-peer updates go through [Iroh](https://www.iroh.computer/)
(encrypted QUIC, hole punching, relays). BitTorrent does not change.

## Principle

- Each service has an Iroh key (`iroh-key` in the data folder, never passed on).
- The protocol stays the listing server's HTTP, carried in QUIC streams
  (ALPN `veldra/http/1`). Each peer reached through Iroh gets a local alias
  `127.0.0.1:port` in the peer list: the rest of the service calls it like
  any other peer. On the receiving side, the stream is handed to the local listing server,
  with the Iroh id (proven by the handshake) as the origin.
- Ed25519 signatures of listings and presence, message sealing (`seal.rs`):
  unchanged. Iroh also encrypts the whole transport.

## Relays, with no n0 server at all

- n0's default relays are turned off. Any Veldra reachable from the Internet (open
  port, public IP, VPS, headless relay `VELDRA_RELAIS=1`) runs an Iroh
  relay on its listing port (TCP 47812, path `/relay`) and announces itself every day at the
  relay rendezvous of the mainline DHT (`veldra:relais-iroh:v1:<UTC date>`).
- The relay's address discovery (QAD) listens on UDP on the listing port + 5 (47817).
- A PC behind CGNAT finds relays in the DHT and from other peers, registers
  with them, and the others reach it that way. Iroh then tries hole punching.
- If a relay goes down (a VPS, for example), the others take over: nothing
  depends on a specific machine.
- Behind a VPN (Settings › VPN), Iroh only uses the VPN's network card and does not use
  relays (their connections would not go through the VPN).

## Step-by-step directory

`GET /v1/iroh` gives the service's card (id, relay, addresses), the Iroh peers
reached in the last 30 minutes and the known relays. A received card is only passed on
to others after a successful connection. `POST /v1/iroh` (only through Iroh) lets
a peer give its updated card.

## Older versions

The HTTP on port 47812 stays open for versions without Iroh: they still see
the new ones, and the new ones see them. Between two recent versions, Iroh goes
first: the HTTP address of a peer reached through Iroh is removed from the peer list. HTTP
will be removed in a later version, when the old ones have disappeared.

## Mesh

A Veldra reached only through a relay (closed router, CGNAT) appears as a ring.
Settings › Network shows the number of Iroh links and whether this PC acts as a relay.

## Network tests

`VELDRA_DHT_AMORCE=ip:port,...` replaces the global DHT with a private DHT (lab),
`VELDRA_IROH_DEBUG=1` details connections in the log.
