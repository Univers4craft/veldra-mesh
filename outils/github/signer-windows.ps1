# Signature Authenticode des exécutables Windows (workflow « Paquets »).
# Voir docs/SIGNATURE-WINDOWS.md.
#
# Usage :
#   pwsh signer-windows.ps1 azure <fichier.exe>…
#       Signe les fichiers sur place avec Azure Artifact Signing (la clé
#       reste dans le HSM de Microsoft). Lit AZURE_TENANT_ID, AZURE_CLIENT_ID,
#       AZURE_CLIENT_SECRET, AZURE_SIGNATURE_URL, AZURE_SIGNATURE_COMPTE et
#       AZURE_SIGNATURE_PROFIL.
#       (La voie SignPath, elle, passe par l'action GitHub de SignPath.)
#   pwsh signer-windows.ps1 verifier <fichier.exe|dossier>…
#       Exige une signature valide et horodatée sur chaque .exe, y compris
#       dans les .zip d'un dossier donné. Si SIGNATURE_WINDOWS_EDITEUR est
#       défini, le nom de l'éditeur du certificat doit le contenir.
param(
    [Parameter(Mandatory = $true, Position = 0)][ValidateSet('azure', 'verifier')][string]$Action,
    [Parameter(Mandatory = $true, Position = 1, ValueFromRemainingArguments = $true)][string[]]$Chemins
)
$ErrorActionPreference = 'Stop'

# Module PowerShell officiel de Microsoft (celui de l'action
# Azure/artifact-signing-action), à version fixée.
$VersionModule = '0.1.22'
$Horodatage = 'http://timestamp.acs.microsoft.com'

function Signer-Azure([string[]]$Fichiers) {
    foreach ($nom in 'AZURE_TENANT_ID', 'AZURE_CLIENT_ID', 'AZURE_CLIENT_SECRET', 'AZURE_SIGNATURE_URL', 'AZURE_SIGNATURE_COMPTE', 'AZURE_SIGNATURE_PROFIL') {
        if ([string]::IsNullOrWhiteSpace([Environment]::GetEnvironmentVariable($nom))) {
            throw "$nom manquant : voir docs/SIGNATURE-WINDOWS.md"
        }
    }
    if (-not (Get-Module -ListAvailable -Name ArtifactSigning | Where-Object { $_.Version -eq [version]$VersionModule })) {
        Install-Module -Name ArtifactSigning -RequiredVersion $VersionModule -Force -Scope CurrentUser -Repository PSGallery
    }
    Import-Module ArtifactSigning -RequiredVersion $VersionModule
    $absolus = $Fichiers | ForEach-Object { (Resolve-Path -LiteralPath $_).Path }
    foreach ($f in $absolus) {
        if ($f.Contains(',')) { throw "virgule dans le chemin, non pris en charge : $f" }
    }
    $params = @{
        Endpoint               = $env:AZURE_SIGNATURE_URL
        CodeSigningAccountName = $env:AZURE_SIGNATURE_COMPTE
        CertificateProfileName = $env:AZURE_SIGNATURE_PROFIL
        Files                  = ($absolus -join ',')
        FileDigest             = 'SHA256'
        TimestampRfc3161       = $Horodatage
        TimestampDigest        = 'SHA256'
        Description            = 'Veldra Mesh'
        DescriptionUrl         = 'https://github.com/veldra-opensource/veldra-mesh'
    }
    Invoke-ArtifactSigning @params
    Verifier $absolus
}

function Verifier([string[]]$Fichiers) {
    $exes = @()
    $temp = Join-Path ([IO.Path]::GetTempPath()) ("verif-signature-" + [guid]::NewGuid())
    foreach ($c in $Fichiers) {
        if (Test-Path -LiteralPath $c -PathType Container) {
            $exes += Get-ChildItem -LiteralPath $c -Filter *.exe -File | ForEach-Object FullName
            # Versions portables : les .exe dans le zip doivent être signés aussi.
            foreach ($zip in Get-ChildItem -LiteralPath $c -Filter *.zip -File) {
                $d = Join-Path $temp $zip.BaseName
                Expand-Archive -LiteralPath $zip.FullName -DestinationPath $d
                $exes += Get-ChildItem -LiteralPath $d -Filter *.exe -File -Recurse | ForEach-Object FullName
            }
        } else {
            $exes += (Resolve-Path -LiteralPath $c).Path
        }
    }
    if ($exes.Count -eq 0) { throw 'aucun .exe à vérifier' }
    $editeur = $env:SIGNATURE_WINDOWS_EDITEUR
    $erreurs = 0
    foreach ($f in $exes) {
        $s = Get-AuthenticodeSignature -LiteralPath $f
        $sujet = if ($s.SignerCertificate) { $s.SignerCertificate.Subject } else { '(aucun certificat)' }
        $probleme = $null
        if ($s.Status -ne 'Valid') {
            $probleme = "signature $($s.Status) : $($s.StatusMessage)"
        } elseif (-not $s.TimeStamperCertificate) {
            # Sans horodatage, la signature expire avec le certificat.
            $probleme = 'signature sans horodatage'
        } elseif ($editeur -and -not $sujet.Contains($editeur)) {
            $probleme = "éditeur inattendu ($sujet), attendu : $editeur"
        }
        if ($probleme) {
            Write-Host "::error file=${f}::${probleme}"
            $erreurs++
        } else {
            Write-Host "$f : signé par $sujet, horodaté"
        }
    }
    if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp -Recurse -Force }
    if ($erreurs -gt 0) { throw "$erreurs exécutable(s) mal signé(s)" }
}

switch ($Action) {
    'azure' { Signer-Azure $Chemins }
    'verifier' { Verifier $Chemins }
}
