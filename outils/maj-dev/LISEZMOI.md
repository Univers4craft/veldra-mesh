# Mise à jour automatique (PC de développement)

Toutes les 2 minutes, `veldra-maj-dev.timer` lance `maj-dev.sh`, qui regarde si la branche suivie a avancé. Si c'est le cas, il fait ceci :

1. Il compile et teste la nouvelle version dans un dossier à part.
2. Si elle échoue, elle n'est **pas** installée. Le journal se trouve dans `~/.local/state/veldra-maj-dev/`.
3. Si tout passe, il garde l'ancienne version dans une branche `avant-<commit>`, installe la nouvelle, puis redémarre `veldrad` et l'application si elle était ouverte.

Installation :

    install -m755 maj-dev.sh ~/.local/bin/veldra-maj-dev
    cp veldra-maj-dev.service veldra-maj-dev.timer ~/.config/systemd/user/
    # régler VELDRA_CODE dans le .service, puis :
    systemctl --user daemon-reload
    systemctl --user enable --now veldra-maj-dev.timer

Ce mécanisme ne sert qu'au PC de développement, et il ne publie rien. Les mises à jour des utilisateurs sont compilées et signées sur GitHub, après validation du créateur : voir `docs/MISES-A-JOUR.md`.

## Quand installer

Une installation redémarre le service. Par défaut, maj-dev attend que
l'application Veldra Mesh soit fermée (`VELDRA_QUAND=ferme`). Autres choix,
dans `veldra-maj-dev.service` : `VELDRA_QUAND=nuit` (entre 3 h et 6 h) ou
`VELDRA_QUAND=toujours` (tout de suite).

L'icône de la zone de notification (`veldra --barre`) ne compte pas comme
une application ouverte : elle ne bloque pas les installations. Elle voit
la nouvelle version dans les 10 secondes et redémarre seule dessus.
