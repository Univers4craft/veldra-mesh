# Contrôles de sécurité automatiques de Veldra Mesh (application, service
# veldrad, image Docker du serveur/NAS), sur la machine de test Windows.
# Lancé par .forgejo/workflows/securite.yml, ou à la main depuis le dépôt :
#   powershell -NoProfile -ExecutionPolicy Bypass -File outils\securite\controles.ps1 -Controle tout
#
# Contrôles (détail : docs/SECURITE.md) :
#   dependances  cargo deny (avis RustSec, licences, sources, doublons) et
#                cargo audit (avis RustSec), sur Cargo.lock et fuzz/Cargo.lock ;
#   clippy       clippy strict (-D warnings + lints choisis) ;
#   codeql       analyse statique CodeQL du Rust et du JavaScript de l'interface ;
#   docker       hadolint (Dockerfile), trivy (configuration, failles des
#                dépendances, secrets ; la nuit : image Debian de base).
# Les outils sont installés hors du dépôt, dans $env:VELDRA_OUTILS_SECURITE
# (C:\outils-securite par défaut) : codeql\, bin\trivy.exe, bin\hadolint.exe.
param(
    [ValidateSet('dependances', 'clippy', 'codeql', 'docker', 'tout')]
    [string]$Controle = 'tout',
    [string]$Depot = (Get-Location).Path,
    [string]$Resultats = '',
    # Contrôles longs de la nuit (image Docker de base, CodeQL complet).
    [switch]$Nuit,
    # Langages analysés par CodeQL (le Rust demande beaucoup de mémoire : la
    # nuit seulement, seul sur la machine).
    [ValidateSet('javascript', 'rust')]
    [string[]]$Langues = @('javascript'),
    # Mémoire laissée à CodeQL, en Mo.
    [int]$RamCodeQL = 2048
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$Outils = if ($env:VELDRA_OUTILS_SECURITE) { $env:VELDRA_OUTILS_SECURITE } else { 'C:\outils-securite' }
if (-not $Resultats) { $Resultats = Join-Path $Depot 'resultats-securite' }
New-Item -ItemType Directory -Force $Resultats | Out-Null
Set-Location $Depot
$env:CARGO_TERM_COLOR = 'never'
$script:echecs = @()

function Etape($texte) { "`n=== $texte" }
function Lancer([string]$nom, [scriptblock]$bloc) {
    # Sous PowerShell 5.1, une ligne sur stderr (cargo l'y écrit toujours)
    # deviendrait une erreur fatale avec « Stop » : seul le code de sortie compte.
    $ErrorActionPreference = 'Continue'
    & $bloc 2>&1 | ForEach-Object { "$_" }
    if ($LASTEXITCODE -ne 0) {
        "  ÉCHEC  $nom (code $LASTEXITCODE)"
        $script:echecs += $nom
    } else {
        "  OK  $nom"
    }
}

# Lints clippy en plus de ceux par défaut : choisis pour la sécurité et la
# robustesse, sans le bruit du groupe « pedantic » entier.
$LintsClippy = @(
    '-D', 'warnings',
    '-D', 'clippy::dbg_macro',
    '-D', 'clippy::todo',
    '-D', 'clippy::unimplemented',
    '-D', 'clippy::mem_forget',
    '-D', 'clippy::undocumented_unsafe_blocks',
    '-D', 'clippy::unnecessary_safety_comment',
    '-D', 'clippy::lossy_float_literal',
    '-D', 'clippy::rc_mutex',
    '-D', 'clippy::manual_ok_or',
    '-D', 'clippy::inefficient_to_string'
)

function Dependances {
    Etape 'cargo deny (avis RustSec, licences, sources, doublons)'
    Lancer 'cargo deny' { cargo deny --locked check --show-stats }
    Lancer 'cargo deny (fuzz)' { cargo deny --manifest-path fuzz/Cargo.toml check advisories sources }
    Etape 'cargo audit (avis RustSec)'
    Lancer 'cargo audit' { cargo audit --file Cargo.lock }
    Lancer 'cargo audit (fuzz)' { cargo audit --file fuzz/Cargo.lock }
}

function Clippy {
    Etape 'clippy strict : veldra-core, veldrad, fuzz'
    Lancer 'clippy' { cargo clippy --locked -p veldra-core -p veldrad --all-targets -- @LintsClippy }
    Lancer 'clippy (fuzz)' { cargo clippy --manifest-path fuzz/Cargo.toml --all-targets -- -D warnings }
}

function CodeQL {
    $codeql = Join-Path $Outils 'codeql\codeql.exe'
    # Dossier fixe : le chemin court (8.3) de %TEMP% fait échouer l'extracteur.
    $bases = if ($env:VELDRA_CODEQL_BASES) { $env:VELDRA_CODEQL_BASES } else { 'C:\ci\cache\codeql' }
    New-Item -ItemType Directory -Force $bases | Out-Null
    $suite = if ($Nuit) { 'security-and-quality' } else { 'security-extended' }
    foreach ($langue in $Langues) {
        Etape "CodeQL $langue ($suite)"
        $base = Join-Path $bases $langue
        Lancer "codeql $langue (base)" {
            & $codeql database create $base --language=$langue --build-mode=none `
                --source-root=. --overwrite --threads=2 --ram=$RamCodeQL `
                --codescanning-config=.github/codeql/codeql-config.yml
        }
        $sarif = Join-Path $Resultats "codeql-$langue.sarif"
        Lancer "codeql $langue (analyse)" {
            & $codeql database analyze $base "codeql/$langue-queries:codeql-suites/$langue-$suite.qls" `
                --format=sarif-latest --output=$sarif --threads=2 --ram=$RamCodeQL
        }
        if (Test-Path $sarif) {
            $res = (Get-Content -Raw -Encoding UTF8 $sarif | ConvertFrom-Json).runs[0].results
            $graves = @($res | Where-Object { $_.level -eq 'error' })
            "  $($res.Count) résultat(s), dont $($graves.Count) grave(s)"
            foreach ($r in $res | Select-Object -First 40) {
                $loc = $r.locations[0].physicalLocation
                "  [$($r.level)] $($r.ruleId) $($loc.artifactLocation.uri):$($loc.region.startLine)"
            }
            if ($graves.Count -gt 0) { $script:echecs += "codeql $langue : $($graves.Count) grave(s)" }
        }
    }
}

function Docker {
    $trivy = Join-Path $Outils 'bin\trivy.exe'
    $hadolint = Join-Path $Outils 'bin\hadolint.exe'
    Etape 'hadolint (Dockerfile)'
    Lancer 'hadolint' { & $hadolint Dockerfile }
    Etape 'trivy : configuration (Dockerfile, compose)'
    Lancer 'trivy config' { & $trivy config --quiet --exit-code 1 --severity HIGH,CRITICAL . }
    Etape 'trivy : failles des dépendances et secrets dans le dépôt'
    Lancer 'trivy fs' {
        & $trivy fs --quiet --exit-code 1 --severity HIGH,CRITICAL --scanners vuln,secret `
            --skip-dirs target --skip-dirs fuzz/target --skip-dirs app/ui/node_modules .
    }
    if ($Nuit) {
        $debian = (Select-String -Path Dockerfile -Pattern '^ARG DEBIAN=(.+)$').Matches[0].Groups[1].Value
        Etape "trivy : image de base debian:$debian-slim"
        Lancer 'trivy image' {
            & $trivy image --quiet --exit-code 1 --severity CRITICAL --ignore-unfixed "debian:$debian-slim"
        }
    }
}

switch ($Controle) {
    'dependances' { Dependances }
    'clippy' { Clippy }
    'codeql' { CodeQL }
    'docker' { Docker }
    'tout' { Dependances; Clippy; Docker; CodeQL }
}

if ($script:echecs.Count -gt 0) {
    "`nÉchecs : $($script:echecs -join ' ; ')"
    exit 1
}
"`nTous les contrôles demandés sont verts."
exit 0
