# Relais Veldra Mesh (Réglages › Serveur)

Un relais est le service `veldrad`, lancé sans fenêtre sur un serveur
Debian/Ubuntu (systemd requis). Il garde les fiches du réseau et les ressert
(serveur de fiches, DHT, rendez-vous) quand les PC des utilisateurs sont
éteints. Il reçoit les mises à jour signées du réseau comme n'importe quel
Veldra (seul `veldrad` est installé).

Pour un NAS (Synology, QNAP…) ou une machine avec Docker, sans SSH ni
systemd, voir plutôt l'image Docker : [DOCKER.md](DOCKER.md). Elle fait
tourner le même relais et l'application s'y connecte en direct, sur le réseau
local, avec le jeton du conteneur (`service/src/direct/`).

Le relais n'a **aucune interface web**. L'application s'y connecte en SSH
(`service/src/serveur/`, bibliothèque russh) et le pilote toute seule :

| Action | Sur le serveur |
| --- | --- |
| Installer / mettre à jour | envoi de `veldrad` et du script `veldra-relais`, puis `veldra-relais installer` |
| État | `veldra-relais etat` → `veldrad relais-etat` (JSON) |
| Réglages | `veldra-relais config` (JSON sur l'entrée) → `veldrad relais-config`, puis relance |
| Journal | `veldra-relais journal` |
| Démarrer, arrêter, relancer | `veldra-relais demarrer|arreter|redemarrer` |
| Désinstaller | `veldra-relais desinstaller [--donnees]` |

- Compte normal : tout reste dans le compte (`~/.local/share/veldra-relais`,
  service systemd utilisateur). `loginctl enable-linger` le garde allumé
  après la déconnexion ; si le compte a `sudo`, le mot de passe SSH sert à
  l'activer (passé sur l'entrée standard, jamais en argument).
- root : compte système `veldra-relais`, service système, ports ouverts dans
  ufw s'il est actif. Journal dans `/var/log/veldra-relais/` (dossier de root :
  le compte du relais ne peut pas y placer de lien symbolique suivi par root).
- Le service envoyé est celui du PC s'il tourne sur le même système, sinon
  celui de la dernière version publiée, demandé aux autres Veldra (empreinte
  vérifiée).
- Secrets SSH : trousseau du système (`serveur:password`, `serveur:key`,
  `serveur:passphrase`). La clé du serveur est retenue à la première
  connexion ; si elle change, l'application refuse tant qu'on ne l'a pas
  acceptée.
- Sur le relais (`VELDRA_RELAIS=1`), le trousseau n'est jamais sollicité.

Essai réel (conteneur avec systemd et sshd) :

```
VELDRA_TEST_SSH=hôte:port:utilisateur VELDRA_TEST_SSH_PASSWORD=… \
VELDRA_TEST_BINAIRE=target/release/veldrad \
cargo test -p veldrad -- --ignored vrai_serveur --nocapture
```

## Maillage et réseau

Un relais se signale par l'en-tête `X-Veldra-Relais` (identifiant anonyme tiré
de sa clé de nœud, ni adresse ni pseudo), à la fois sur les pages de fiches
qu'il sert et sur les demandes qu'il fait aux autres Veldra. Chaque Veldra
retient les relais vus depuis moins de 30 minutes (`GET /v1/maillage/relais`)
et le Maillage les dessine en losanges verts. Sur une machine qui porte
elle-même une adresse publique (VPS), l'UPnP n'est pas tenté : état « direct ».
