# Pre-release checks, on the Windows test machine.
# Run by .forgejo/workflows/verification.yml (on demand), or by hand from the
# repository:
#   powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((Get-Content -Raw -Encoding UTF8 'outils\circuit\verifier-avant-publication.ps1')))"
#
# What is checked (details and manual part: docs/ORGANISATION.md):
#   1. the candidate version (veldrad + app) builds on Windows;
#   2. the latest published version (portable, from GitHub) starts;
#   3. update: the candidate replaces the previous one on the same data
#      (settings and token kept, version number changed);
#   4. share scan: folder analysis + .torrent creation;
#   5. Torznab (what Prowlarr/Radarr call): caps and search;
#   6. mesh: mesh relays are reached.
# Nothing is published on the mesh: no nickname, no share declared.
#
# A Veldra Mesh already running on the PC (port 47811 taken) is stopped during
# the checks, then restarted in the user's session with the same arguments.
param(
    [string]$Depot = 'C:\ci\veldra-mesh-verification',
    [string]$Travail = 'C:\ci\verification',
    # Folder to analyse (empty = small test folder created here).
    [string]$Partage = '',
    # Starting version (empty = latest "v*" version published on GitHub).
    [string]$Precedente = '',
    [switch]$SansCompilation
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$Api = 'http://127.0.0.1:47811'
$script:echecs = @()
$script:avertissements = @()

function Etape($texte) { "`n=== $texte" }
function Ok($texte) { "  OK  $texte" }
function Echec($texte) { "  ÉCHEC  $texte"; $script:echecs += $texte }
function Avertir($texte) { "  ATTENTION  $texte"; $script:avertissements += $texte }

function Appel([string]$methode, [string]$chemin, $corps = $null, [int]$delai = 30) {
    $jeton = (Get-Content -Raw "$script:donnees\api-token").Trim()
    $p = @{ Method = $methode; Uri = "$Api$chemin"; TimeoutSec = $delai; UseBasicParsing = $true
            Headers = @{ Authorization = "Bearer $jeton" } }
    if ($null -ne $corps) {
        $p.Body = [Text.Encoding]::UTF8.GetBytes(($corps | ConvertTo-Json -Depth 20 -Compress))
        $p.ContentType = 'application/json; charset=utf-8'
    }
    try { $r = Invoke-WebRequest @p } catch {
        $detail = try { (New-Object IO.StreamReader($_.Exception.Response.GetResponseStream())).ReadToEnd() } catch { '' }
        throw "$methode $chemin : $($_.Exception.Message) $detail"
    }
    $texte = [Text.Encoding]::UTF8.GetString($r.RawContentStream.ToArray())
    if ($texte) { $texte | ConvertFrom-Json } else { $null }
}

function Attendre([scriptblock]$condition, [int]$secondes, [string]$quoi) {
    $fin = (Get-Date).AddSeconds($secondes)
    while ((Get-Date) -lt $fin) {
        try { $v = & $condition; if ($v) { return $v } } catch { }
        Start-Sleep -Seconds 2
    }
    throw "délai dépassé ($secondes s) : $quoi"
}

function Demarrer([string]$dossier) {
    $script:donnees = Join-Path $dossier 'donnees'
    $p = Start-Process -FilePath (Join-Path $dossier 'veldrad.exe') -ArgumentList 'run' `
        -WorkingDirectory $dossier -WindowStyle Hidden -PassThru `
        -RedirectStandardError (Join-Path $Travail "veldrad-$((Get-Date).Ticks).log")
    Attendre { (Test-Path "$script:donnees\api-token") -and (Appel GET '/v1/maj' -delai 5) } 120 'démarrage de veldrad' | Out-Null
    $p
}

function Arreter($process) {
    try { Appel POST '/v1/arret' @{} -delai 5 | Out-Null } catch { }
    if (-not $process.WaitForExit(20000)) { $process.Kill() }
    Start-Sleep -Seconds 2
}

# Restarts a program in the user's open session (short-lived scheduled
# task): neither the SSH session nor the runner job keeps it alive.
function Relancer([string]$exe, [string]$arguments) {
    $service = New-Object -ComObject Schedule.Service; $service.Connect()
    $dossier = $service.GetFolder('\')
    $tache = $service.NewTask(0)
    $tache.Principal.LogonType = 3          # session interactive
    $tache.Settings.DisallowStartIfOnBatteries = $false
    $tache.Settings.ExecutionTimeLimit = 'PT0S'
    $action = $tache.Actions.Create(0); $action.Path = $exe; $action.Arguments = $arguments
    $action.WorkingDirectory = Split-Path $exe
    $t = $dossier.RegisterTaskDefinition('VeldraVerificationRelance', $tache, 6, $null, $null, 3)
    $t.Run($null) | Out-Null
    Start-Sleep -Seconds 3
    $dossier.DeleteTask('VeldraVerificationRelance', 0)
}

$aRelancer = @()

try {
    New-Item -ItemType Directory -Force $Travail | Out-Null
    Get-ChildItem $Travail -Exclude '*.log' | Remove-Item -Recurse -Force

    # --- 1. Build the candidate.
    Etape '1. Compilation de la version candidate (release)'
    Set-Location $Depot
    $commit = (git rev-parse HEAD).Trim()
    "  Commit : $commit"
    if (-not $SansCompilation) {
        $ErrorActionPreference = 'Continue'   # cargo écrit sa progression sur stderr
        cargo build --release --locked -p veldrad -p veldra 2>&1 | ForEach-Object { "$_" }
        $ErrorActionPreference = 'Stop'
        if ($LASTEXITCODE -ne 0) { Echec 'compilation release (veldrad + application)'; throw 'compilation impossible' }
    }
    $commit = (git rev-parse HEAD).Trim()   # au cas où le dossier aurait bougé pendant la compilation
    $candidate = Join-Path $Depot 'target\release'
    Ok 'veldrad.exe et veldra.exe compilés'

    # --- Veldra Mesh already running on this PC: stopped during the checks.
    $installes = @(Get-CimInstance Win32_Process -Filter "Name = 'veldrad.exe' OR Name = 'veldra.exe'" |
        Where-Object { $_.ExecutablePath -and -not $_.ExecutablePath.StartsWith($Travail, 'OrdinalIgnoreCase') })
    $aRelancer = @($installes | ForEach-Object {
        # Original arguments: the command line without the exe path.
        $ligne = "$($_.CommandLine)".Trim()
        $args0 = if ($ligne.StartsWith('"')) { $ligne.Substring($ligne.IndexOf('"', 1) + 1) } else { $ligne.Substring([Math]::Min($ligne.Length, $_.ExecutablePath.Length)) }
        [pscustomobject]@{ Exe = $_.ExecutablePath; Arguments = $args0.Trim(); Nom = $_.Name }
    } | Sort-Object Nom -Descending)   # veldrad avant veldra
    if ($installes) {
        Etape 'Arrêt du Veldra Mesh en cours (relancé à la fin)'
        $aRelancer | ForEach-Object { "  $($_.Exe) $($_.Arguments)" }
        $installes | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
        Start-Sleep -Seconds 3
    }

    # --- 2. Latest published version.
    Etape '2. Dernière version publiée (portable)'
    $rels = Invoke-RestMethod 'https://api.github.com/repos/Veldra-opensource/veldra-mesh/releases?per_page=30' -Headers @{ 'User-Agent' = 'veldra-verification' }
    $rel = $rels | Where-Object { -not $_.draft -and -not $_.prerelease -and $_.tag_name -like 'v*' -and
        (-not $Precedente -or $_.tag_name -eq $Precedente) } | Select-Object -First 1
    if (-not $rel) { throw "version de départ introuvable sur GitHub ($Precedente)" }
    $zip = $rel.assets | Where-Object { $_.name -like '*-Windows-portable.zip' } | Select-Object -First 1
    "  $($rel.tag_name) : $($zip.name)"
    $app = Join-Path $Travail 'app'
    Invoke-WebRequest $zip.browser_download_url -OutFile "$Travail\precedente.zip" -UseBasicParsing
    Expand-Archive "$Travail\precedente.zip" $app -Force
    if (-not (Test-Path "$app\portable")) { Echec 'le zip portable n''a pas le fichier « portable »' }
    $p = Demarrer $app
    $avant = Appel GET '/v1/maj'
    Ok "$($rel.tag_name) démarre (build $($avant.build), commit $($avant.commit))"

    # Marker setting, to check that the update keeps the data.
    $reglages = Appel GET '/v1/settings'
    $reglages.max_active_downloads = 7
    Appel PUT '/v1/settings' $reglages | Out-Null
    $jetonAvant = (Get-Content -Raw "$app\donnees\api-token").Trim()
    Arreter $p

    # --- 3. Update to the candidate, same data.
    Etape '3. Mise à jour : la candidate remplace la précédente'
    Copy-Item "$candidate\veldrad.exe", "$candidate\veldra.exe" $app -Force
    $p = Demarrer $app
    $apres = Appel GET '/v1/maj'
    if ($apres.commit -and $commit.StartsWith($apres.commit) -or $apres.commit -and $apres.commit.StartsWith($commit.Substring(0, 7))) {
        Ok "la candidate tourne (build $($apres.build), commit $($apres.commit))"
    } else { Echec "commit inattendu après mise à jour : $($apres.commit) (attendu $commit)" }
    if ($apres.build -lt $avant.build) { Echec "le build recule : $($avant.build) -> $($apres.build)" }
    if ((Appel GET '/v1/settings').max_active_downloads -eq 7) { Ok 'réglages gardés' } else { Echec 'réglages perdus à la mise à jour' }
    if ((Get-Content -Raw "$app\donnees\api-token").Trim() -eq $jetonAvant) { Ok 'jeton d''API gardé' } else { Echec 'jeton d''API changé' }

    # --- 4. Share scan.
    Etape '4. Scan d''un partage'
    if (-not $Partage) {
        $Partage = Join-Path $Travail 'partage'
        $film = Join-Path $Partage 'Film.De.Verification.2024.1080p.WEB'
        New-Item -ItemType Directory -Force $film | Out-Null
        $octets = New-Object byte[] (3MB); (New-Object Random 42).NextBytes($octets)
        [IO.File]::WriteAllBytes("$film\Film.De.Verification.2024.1080p.WEB.mkv", $octets)
    }
    $analyse = Attendre { $a = Appel POST '/v1/shares/analyse' @{ path = $Partage; fresh = $true }; if ($a.done) { $a } } 600 'analyse du partage'
    if ($analyse.items.Count -gt 0) { Ok "analyse : $($analyse.items.Count) élément(s) en $($analyse.ms) ms" } else { Echec 'analyse : aucun élément trouvé' }
    # Item path: relative to the analysed folder, with "/".
    $cible = if ($analyse.items.Count -gt 0 -and $analyse.items[0].path) { Join-Path $Partage ($analyse.items[0].path -replace '/', '\') } else { $Partage }
    Appel POST '/v1/outils/torrent' @{ path = $cible } | Out-Null
    $fait = Attendre { $s = Appel GET '/v1/outils/torrent'; if (-not $s.running) { $s } } 900 'création du .torrent'
    if ($fait.error) { Echec "création du .torrent : $($fait.error)" } else { Ok "torrent créé ($([math]::Round($fait.total_bytes / 1MB, 1)) Mo hachés)" }

    # --- 5. Torznab.
    Etape '5. Torznab (Prowlarr, Radarr)'
    $t = Appel GET '/v1/torznab'
    # local_url = http://127.0.0.1:47811/torznab, api_path = /api (what Prowlarr calls).
    $base = "$($t.local_url)".TrimEnd('/'); if (-not $base.EndsWith($t.api_path)) { $base += $t.api_path }
    $caps = Invoke-WebRequest "${base}?t=caps&apikey=$($t.key)" -UseBasicParsing -TimeoutSec 30
    if ($caps.Content -match '<caps') { Ok 'caps' } else { Echec 'caps : réponse inattendue' }
    $rech = Invoke-WebRequest "${base}?t=search&q=test&apikey=$($t.key)" -UseBasicParsing -TimeoutSec 60
    if ($rech.Content -match '<rss') { Ok 'recherche (flux RSS valide)' } else { Echec 'recherche : pas de flux RSS' }
    $refus = try { (Invoke-WebRequest "${base}?t=caps&apikey=mauvaise" -UseBasicParsing -TimeoutSec 30).Content } catch { '' }
    if ($refus -match '<caps') { Echec 'une clé Torznab fausse est acceptée' } else { Ok 'clé fausse refusée' }

    # --- 6. Mesh.
    Etape '6. Maillage'
    try {
        $relais = Attendre { $r = Appel GET '/v1/maillage/relais'; if ($r.relais.Count -gt 0) { $r.relais } } 180 'relais du maillage'
        Ok "relais joints : $($relais -join ', ')"
    } catch { Echec 'aucun relais du maillage joint en 3 min' }
    $scan = Appel GET '/v1/scan'
    if ($scan.sync.peers -gt 0) { Ok "pairs du catalogue : $($scan.sync.peers)" } else { Avertir 'aucun pair du catalogue vu pour l''instant (normal sur un profil neuf)' }

    Arreter $p
} catch {
    Echec "arrêt des vérifications : $($_.Exception.Message)"
    Get-Process veldrad -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($Travail, 'OrdinalIgnoreCase') } | Stop-Process -Force
} finally {
    foreach ($r in $aRelancer) {
        Etape "Relance : $($r.Exe) $($r.Arguments)"
        try { Relancer $r.Exe $r.Arguments; Ok 'relancé' } catch { Avertir "relance impossible de $($r.Exe) : $($_.Exception.Message)" }
    }
}

Etape 'Bilan'
$script:avertissements | ForEach-Object { "  ATTENTION  $_" }
if ($script:echecs.Count) {
    $script:echecs | ForEach-Object { "  ÉCHEC  $_" }
    "Vérifications : $($script:echecs.Count) échec(s). Ne pas publier."
    exit 1
}
'Vérifications automatiques : tout est bon. Reste la partie manuelle de docs/ORGANISATION.md.'
exit 0
