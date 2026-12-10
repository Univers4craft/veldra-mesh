# CodeQL Rust la nuit, seul sur la machine de test (8 Go) : attend que WSL
# ait fini ses tests (ses runners compilent jusqu'à 2 h), arrête WSL pour
# libérer sa mémoire, lance l'analyse avec presque toute la mémoire, puis
# relance les distributions WSL (leurs runners repartent avec systemd).
# Lancé par .forgejo/workflows/securite-nuit.yml.
param(
    [string]$Depot = (Get-Location).Path,
    # Attente maximale de la fin des tests WSL, en minutes.
    [int]$AttenteMax = 90,
    [int]$RamCodeQL = 6000
)

$ProgressPreference = 'SilentlyContinue'

function Charge-WSL {
    # Temps processeur de WSL sur 60 s (en secondes) : presque nul au repos.
    $p = Get-Process vmmemWSL, vmmem -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $p) { return 0 }
    $avant = $p.CPU
    Start-Sleep -Seconds 60
    $p.Refresh()
    return $p.CPU - $avant
}

$limite = (Get-Date).AddMinutes($AttenteMax)
while ((Get-Date) -lt $limite) {
    $charge = Charge-WSL
    if ($charge -lt 5) { break }
    "WSL travaille encore ($([int]$charge) s de processeur par minute) : attente."
}

$distributions = @(wsl.exe -l -q 2>$null | ForEach-Object { ($_ -replace "`0", '').Trim() } | Where-Object { $_ })
"Arrêt de WSL ($($distributions -join ', ')) pour laisser la mémoire à CodeQL."
wsl.exe --shutdown
Start-Sleep -Seconds 10

try {
    & (Join-Path $Depot 'outils\securite\controles.ps1') -Controle codeql -Langues rust `
        -RamCodeQL $RamCodeQL -Depot $Depot -Nuit
    $code = $LASTEXITCODE
} finally {
    # La tâche planifiée qui garde WSL allumé au démarrage (ses processus ne
    # dépendent pas de ce job) ; à défaut, relance directe.
    $tache = Get-ScheduledTask -TaskName 'Veldra - WSL (runners Linux)' -ErrorAction SilentlyContinue
    if ($tache) {
        "Relance de WSL par la tâche « $($tache.TaskName) »."
        Start-ScheduledTask -InputObject $tache
    } else {
        foreach ($d in $distributions) {
            "Relance de WSL : $d"
            Start-Process -WindowStyle Hidden wsl.exe -ArgumentList '-d', $d, '-u', 'root', '--exec', 'sleep', 'infinity'
        }
    }
}
exit $code
