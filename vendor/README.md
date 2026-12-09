# Dépendances corrigées

`librqbit-tracker-comms` 9.1.0 (Apache-2.0, https://github.com/ikatson/rqbit) : le client tracker UDP retombe sur IPv4 si IPv6 est indisponible. Seul `src/tracker_comms_udp.rs` (fonction `UdpTrackerClient::new`) diffère de la version publiée, plus `set_http_client` dans `src/tracker_comms.rs` : sous Windows, le service impose aux trackers HTTP un client web qui part de l'adresse du VPN.

`librqbit-dualstack-sockets` 0.7.0 (Apache-2.0, https://github.com/ikatson/librqbit-dualstack-sockets) : `BindDevice` fonctionne aussi sous Windows (carte retrouvée par son nom, puis IP_UNICAST_IF / IPV6_UNICAST_IF), au lieu de `BindDeviceNotSupported`. Le DHT, les trackers UDP et les connexions aux pairs restent ainsi sur la carte du VPN. Seul `src/bind_device.rs` diffère, et `Cargo.toml` (dépendance windows-sys).

`mainline` 8.0.1 (MIT, https://github.com/pubky/mainline) : crochet `socket_hook` (dans `src/rpc/config.rs`, `src/dht.rs` et `src/rpc/socket.rs`), appelé sur le socket du nœud DHT juste après sa création, avant tout envoi. Le service s'en sert pour lier le nœud DHT de Veldra à la carte du VPN (`vpn::dht_socket_hook`). Le reste est la version publiée.

`netwatch` 0.20.3 (MIT OR Apache-2.0, https://github.com/n0-computer/net-tools) : `set_default_configure` (dans `src/udp.rs`, exporté par `src/lib.rs`), réglage appliqué à tout socket UDP créé sans réglage propre, y compris ceux qu'Iroh recrée après un changement de réseau. Le service s'en sert pour lier les sockets d'Iroh à la carte du VPN avant leur ouverture (`vpn::install_iroh_socket_hook`). Le reste est la version publiée.

`librqbit` 9.1.0 (Apache-2.0, https://github.com/ikatson/rqbit) : méthode publique `TorrentStateLive::add_peer` (dans `src/torrent_state/live/mod.rs`), qui ajoute un pair à un torrent en cours comme la route `add_peers` de l'API HTTP, absente sans la fonction `http-api`. Le service s'en sert pour brancher les partageurs trouvés parmi les Veldra connectés (`partageurs`). Le reste est la version publiée (sans `webui` ni `resources`, inutiles ici).

`app/ui/js/vendor/d3-force.js` : d3-force 3.0.1 (ISC, https://github.com/d3/d3-force) avec d3-quadtree, d3-dispatch et d3-timer, assemblés tels quels en un module ES par esbuild. Sert à la page « Maillage ».
