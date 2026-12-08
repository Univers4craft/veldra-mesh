/**
 * Wiki articles, in English. Block format: see js/wiki.js.
 * Each article has the same `id` as its French version in fr.js.
 */
export const articles = [
    {
        id: 'torznab',
        icon: 'search',
        title: "Connect Prowlarr, Sonarr and Radarr (Torznab)",
        summary: "Let Prowlarr search your Veldra Mesh catalogue like an indexer.",
        blocks: [
            { p: "**Prowlarr** manages \"indexers\" (the places to search for torrents) for **Sonarr** (TV shows) and **Radarr** (movies). Veldra Mesh can present itself to Prowlarr as a **Torznab** indexer: Prowlarr then searches your Veldra Mesh catalogue." },
            { p: "Everything stays at home: Prowlarr queries the catalogue on **your PC**, nothing goes out to the Internet. The key only gives access to search, never to the rest of Veldra Mesh." },
            { go: "Open Settings › Torznab", view: 'reglages', page: 's-torznab' },

            { h: "What you need" },
            { list: [
                "Veldra Mesh running on this PC.",
                "Prowlarr installed (on this PC, or on a NAS or another device at home).",
                "Three things from **Settings › Torznab**: the **address** (like `http://192.168.1.20:47811/torznab`, your PC's local address), the **API path** (`/api`) and the **API key**. The **Copy** buttons put them on the clipboard.",
            ] },

            { h: "Case 1: Prowlarr runs on this PC" },
            { steps: [
                "Open Prowlarr in your browser (usually `http://localhost:9696`).",
                "Go to **Indexers**, then click **Add Indexer**.",
                "Type `Torznab` in the search box and pick **Generic Torznab**.",
                "**Name**: type `Veldra Mesh`.",
                "**URL**: paste the address copied from Settings › Torznab, like `http://192.168.1.20:47811/torznab` (`http://127.0.0.1:47811/torznab` also works when Prowlarr runs directly on this PC, outside Docker).",
                "**API Path**: keep or type `/api`.",
                "**API Key**: paste the key copied from Settings › Torznab.",
                "Click **Test**: a green tick should appear. Then click **Save**.",
            ] },

            { h: "Case 2: Prowlarr runs on a NAS, another PC or in Docker" },
            { p: "The `127.0.0.1` address always means Prowlarr's own machine (or container): anywhere but on this PC, it needs the PC's local address, like `192.168.1.20`." },
            { steps: [
                "In **Settings › Torznab**, check that **Open to the local network** is on (it is by default).",
                "The **Address (URL)** shown is then the PC's address on your network, like `http://192.168.1.20:47811/torznab`. Put it in Prowlarr's **URL** field (the path stays `/api`, the key doesn't change).",
                "If Windows (or the PC's firewall) asks to allow Veldra Mesh, accept for **private networks**: the port used is 47811. On Linux, **Settings › Network › Allow in the firewall** opens it to the local network only.",
            ] },
            { tip: "Prowlarr in Docker on this same PC? For it, `127.0.0.1` means the container, not your PC: use the PC's local address (`192.168.…`) shown in Settings too." },
            { warn: "Never open port 47811 on your router. Veldra Mesh refuses Internet addresses anyway: only local network addresses (router, Docker, Tailscale) can search, with the key. The rest of Veldra Mesh only answers this PC." },

            { h: "Share it with Sonarr and Radarr" },
            { p: "No need to add Veldra Mesh to Sonarr and Radarr by hand: Prowlarr passes its indexers on to them." },
            { steps: [
                "In Sonarr (or Radarr), open **Settings › General** and copy the **API Key**.",
                "In Prowlarr, open **Settings › Apps**, click **+**, then **Sonarr** (or **Radarr**).",
                "**Prowlarr Server**: `http://localhost:9696`; **Sonarr Server**: `http://localhost:8989` (Radarr: `http://localhost:7878`); paste the API Key; **Sync Level**: **Full Sync**.",
                "Click **Test** then **Save**. A few seconds later, Veldra Mesh shows up among Sonarr's or Radarr's indexers.",
            ] },
            { p: "Sonarr and Radarr then send what they pick to **their own** download client (qBittorrent, Transmission…), as with any indexer." },

            { h: "What Prowlarr finds" },
            { list: [
                "The listings in this PC's catalogue, with their torrent name, size, date, category and magnet link.",
                "The same rules as the catalogue: hidden sharers, adult content (if hidden) and dead torrents don't show up.",
                "When your catalogue finds few results (fewer than 5), the question also goes to other Veldra Mesh users, if peer exchange is turned on.",
                "Searches by TMDB id work. A search by IMDb or TVDB id alone returns nothing (listings only know TMDB).",
            ] },

            { h: "Not working?" },
            { list: [
                "**Test fails**: check that Veldra Mesh is running, and that the URL and key were pasted without extra spaces.",
                "**Unauthorized / key refused**: the key may have been changed (**Change the key** button). Copy the new one into Prowlarr.",
                "**Prowlarr on the NAS can't connect**: is **Open to the local network** on? Does the PC's firewall allow port 47811? Is the URL the PC's local address (not `127.0.0.1` or `localhost`)?",
                "**Few results**: your PC's catalogue only holds listings already received from the network. Keep Veldra Mesh running, it keeps receiving new ones.",
            ] },
        ],
    },
    {
        id: 'serveur',
        icon: 'server',
        title: "Install a relay with Docker (server, NAS or Linux PC)",
        summary: "Keep your shares and the network's listings online 24/7, even with your PC off: a Docker container is all it takes.",
        blocks: [
            { p: "A **relay** is Veldra Mesh without a window, installed on a machine that stays on: a rented server (VPS), an old PC running Linux, or a NAS. It keeps the network's listings and serves them to newcomers while PCs are off. It can also share your folders around the clock." },
            { p: "The easiest way is **Docker**: a ready-made image, `ghcr.io/veldra-opensource/veldra-mesh` (amd64 and arm64), a `docker-compose.yml` file and one command. The relay has **no web page**: it is controlled only from the app, in **Settings › Server**." },
            { go: "Open Settings › Server", view: 'reglages', page: 's-serveur' },
            { table: [
                ["Your machine", "Tab to pick in Settings › Server"],
                ["Any machine with Docker (server, Linux PC, 64-bit Raspberry Pi…)", "**Docker**"],
                ["Synology or QNAP NAS", "**NAS**"],
                ["Debian or Ubuntu server without Docker, reached over SSH", "**Linux (Debian, Ubuntu…)**"],
            ] },

            { h: "With Docker (recommended)" },
            { p: "In **Settings › Server**, **Docker** tab, enter `PUID` and `PGID` (your account's numbers, `id` command) and, if you like, the folders to share: the `docker-compose.yml` file fills itself in, ready to copy. Otherwise, the project's template:" },
            { code: "curl -LO https://raw.githubusercontent.com/Veldra-opensource/veldra-mesh/main/docker-compose.yml\ndocker compose up -d\ndocker compose exec veldra-mesh veldrad jeton", copy: true },
            { steps: [
                "On the machine, in an empty folder, save the file as `docker-compose.yml` (for the template, set your `PUID` and `PGID`, and add the folders to share under `volumes:`, for example `- /srv/films:/partages/Films:ro`).",
                "Run `docker compose up -d`.",
                "`docker compose exec veldra-mesh veldrad jeton` prints the **container token** (it also appears in its log on first start). Copy it.",
                "In **Settings › Server**, **Docker** tab, enter the machine's **local address** (like `192.168.1.30`, without `http://`), port `47820`, and paste the token.",
                "Click **Save and connect**. The container's state shows up.",
                "Under **NAS shared folders**, tick the folders to share, then click **Apply to the relay**.",
            ] },
            { warn: "Never open port 47820 on your router: it is only for the app, on the local network. On the router or firewall, open 47812 (TCP and UDP), 47813 (TCP) and 47814 (UDP)." },
            { tip: "On a rented server, the app cannot reach port 47820 over the Internet: link it through Tailscale (a `100.x.y.z` address), or pick the **Linux** tab instead, which goes over SSH." },
            { p: "Without docker compose, the **Docker** tab also gives the matching `docker run` command. The container updates by changing image: `docker compose pull` then `docker compose up -d`." },

            { h: "On a Synology or QNAP NAS" },
            { p: "**NAS** tab of **Settings › Server**: pick **Synology** or **QNAP**, and the steps and the `docker-compose.yml` file adapt to your NAS (`/volume1/…` or `/share/…` paths)." },
            { list: [
                "**Synology** (DSM 7.2 or later): install **Container Manager**, create the `docker/veldra-mesh` folder (with `donnees` and `telechargements`), then **Project › Create** and paste the file. The token is in **Container › veldra-mesh › Log**.",
                "**QNAP**: install **Container Station** (version 3 or later), create `Container/veldra-mesh/donnees` and `telechargements`, then **Applications › Create** and paste the file. The token is in **Containers › veldra-mesh › Logs**.",
                "Then, as with Docker: the NAS's local address, port `47820`, the token, **Save and connect**.",
            ] },
            { p: "Updating: the update button in Container Manager (Project › Action › Build) or Container Station (Recreate)." },

            { h: "Without Docker, on a Debian or Ubuntu server (SSH)" },
            { p: "You need the server's address and an SSH account (username and password, or an SSH key). The server must use systemd, which Debian and Ubuntu do." },
            { steps: [
                "In **Settings › Server**, pick the **Linux (Debian, Ubuntu…)** tab.",
                "Fill in **Server IP address or name**, **SSH port** (often `22`) and **Username**.",
                "**Method**: **Password**, or **SSH key** (**Choose the key file…** button, plus its passphrase if it has one).",
                "Click **Save and connect**. On the first connection, Veldra Mesh remembers the server's key: if it ever changes, it will refuse to connect until you accept it.",
                "Click **Install the relay** and wait for the upload to finish. The message **Relay installed and started** confirms it.",
                "Open the ports shown under **Ports** (the \"To open on the server\" line) in your host's firewall, or on your router if the server is at home.",
                "Click **Refresh**: the state should read **Running** and **Reachable from the Internet: Yes**.",
            ] },
            { tip: "With a regular account, everything stays in that account (the relay keeps running after you log out). With root, Veldra Mesh creates a \"veldra-relais\" system account and opens the ports in ufw itself if it is active." },
            { p: "The SSH password and key are stored in your system's keyring, never in a file." },

            { h: "Configure and monitor the relay" },
            { list: [
                "**Relay settings**: space kept for listings, maximum upload speed, whether to relay adult content, sources (free works from Archive.org, listings from other Veldra Mesh users). Click **Apply to the relay**.",
                "**Updates**: an SSH relay receives the network's signed updates on its own. The **Update now** button appears when this PC has a newer version.",
                "**Relay log**: at the bottom of the page, to understand a problem.",
                "**Uninstall**: either keeping the listings or deleting everything. **Forget this server** only removes the app's connection, the relay keeps running.",
            ] },
            { p: "Your relay shows up anonymously (no address, no username) in the **Mesh**, as a green diamond. It can take up to 25 minutes to appear." },
        ],
    },
    {
        id: 'partages',
        icon: 'folder',
        title: "Share a folder (My shares)",
        summary: "Add a share, as one or several torrents, with an NFO and a description.",
        blocks: [
            { p: "Sharing means picking a folder on your PC. Veldra Mesh turns it into a **torrent**, seeds it with its built-in engine and publishes its **listing** in other users' catalogue. Your files are neither copied nor changed: they stay where they are." },
            { go: "Open My shares", view: 'partages' },

            { h: "Add a share" },
            { steps: [
                "In the left bar, open **My shares**, then click **Add a share**.",
                "**Folder**: click **Choose…** and select the folder to share.",
                "**Displayed title**: the name others will see. Left empty, it's the folder's name.",
                "**Category**: movie, TV show, music, book, software, game… It files the listing in the catalogue.",
                "**Description** (optional): a few lines about the content.",
                "Click **Save**. The share appears as **Preparing the torrent…** with a percentage: Veldra Mesh reads the files once. When it says **Shared**, it's online.",
            ] },
            { tip: "A clear folder name, like `The Title (2021)`, helps Veldra Mesh recognise the work and find its poster and synopsis by itself." },
            { warn: "Keep Veldra Mesh running: a share is only available while your PC is on. To share around the clock, see the \"Install a relay with Docker (server, NAS or Linux PC)\" guide." },

            { h: "A folder full of movies or shows: one torrent per subfolder" },
            { p: "If your folder holds many works (for example `Movies/` with one subfolder per movie), tick **One torrent per subfolder (library)**. Each subfolder then becomes its own torrent, with its own listing and poster, instead of one huge torrent." },
            { list: [
                "Veldra Mesh ticks this box by itself when it finds several subfolders. Untick it to share everything as a single torrent.",
                "Subfolders added later are shared automatically.",
                "The share then reads **Library** with a counter, for example \"12 shared of 14\".",
            ] },

            { h: "You already have this folder's .torrent" },
            { p: "The **Existing .torrent file (optional)** field is for a folder that came from a **public** torrent you kept. Veldra Mesh then only checks the files instead of reading everything, and seeds the same torrent (without its tracker). The original .torrent isn't changed." },
            { warn: "A **private** .torrent (from a private tracker) is refused: those sites' rules forbid sharing it elsewhere. Leave the field empty and Veldra Mesh will create a public torrent." },

            { h: "Add an NFO" },
            { p: "An **NFO** is a small text file (`.nfo` extension) describing a release: quality, languages, notes from the uploader… Veldra Mesh attaches it to the listing so others can read it before downloading." },
            { steps: [
                "Put the `.nfo` file **in the shared folder** (or one of its subfolders). For a single shared file, put it next to it with the same name, for example `movie.mkv` and `movie.nfo`.",
                "Add the share as usual: the NFO is found automatically. If there are several, the largest one wins.",
            ] },
            { tip: "Old NFOs with drawings made of special characters (DOS encoding) are converted properly. An NFO over 64 KB is ignored, and only the first 6,000 characters are published." },

            { h: "The Info button" },
            { p: "Each share has a **Share info (details, NFO)** button showing everything its listing publishes: resolution, codec, audio, languages, subtitles, length, the work's synopsis and the NFO. That's exactly what other users will see." },

            { h: "Edit or remove a share" },
            { list: [
                "**Edit share**: change the title, category or description; the listing is published again.",
                "**Delete**: Veldra Mesh stops seeding, removes the share from the list and its listing from the catalogue. **Your files stay on disk**, nothing is erased.",
            ] },
            { p: "By adding a share, you are responsible for it: only share what you have the right to distribute." },
        ],
    },
];
