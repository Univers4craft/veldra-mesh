# One heavy job at a time on the Windows test machine (8 GB): build, tests,
# clippy, CodeQL, pre-release checks, WSL jobs. Every job on the machine takes
# this lock before working and gives it back at the end; a job that finds it
# taken waits. The WSL runners use the same lock (machine-lock.sh), through
# /mnt/c. By hand: take it before a heavy command, give it back after.
#   machine-lock.ps1 take -Who "by hand"   ...   machine-lock.ps1 give -Who "by hand"
param(
    [Parameter(Mandatory)][ValidateSet('take', 'give')][string]$Action,
    [Parameter(Mandatory)][string]$Who,
    # Longest wait for the lock, in minutes.
    [int]$WaitMax = 300,
    # A lock older than this (hours) was left by a job that died: taken over.
    [int]$StaleHours = 6
)

$lock = 'C:\ci\machine-lock'
$owner = Join-Path $lock 'owner'

function Get-Owner {
    try { (Get-Content -Raw -Encoding UTF8 $owner -ErrorAction Stop).Trim() } catch { '' }
}

if ($Action -eq 'give') {
    $current = Get-Owner
    if ($current -and -not $current.StartsWith("$Who|")) {
        "Lock held by someone else ($current): left alone."
        exit 0
    }
    Remove-Item -Recurse -Force $lock -ErrorAction SilentlyContinue
    'Machine lock given back.'
    exit 0
}

$deadline = (Get-Date).AddMinutes($WaitMax)
$said = ''
while ($true) {
    try {
        New-Item -ItemType Directory -Path $lock -ErrorAction Stop | Out-Null
        $stamp = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
        [IO.File]::WriteAllText($owner, "$Who|$stamp")
        "Machine lock taken: $Who"
        exit 0
    } catch {
        $current = Get-Owner
        $since = 0
        if ($current -match '\|(\d+)$') { $since = [int64]$Matches[1] }
        $now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
        $age = if ($since) { $now - $since } else { (New-TimeSpan (Get-Item $lock).CreationTimeUtc ([DateTime]::UtcNow)).TotalSeconds }
        if ($age -gt $StaleHours * 3600) {
            "Stale lock ($current), taken over."
            Remove-Item -Recurse -Force $lock -ErrorAction SilentlyContinue
            continue
        }
        if ((Get-Date) -gt $deadline) {
            "Machine still busy after $WaitMax min ($current)."
            exit 1
        }
        if ($said -ne $current) { "Machine busy ($($current -replace '\|\d+$', '')): waiting."; $said = $current }
        Start-Sleep -Seconds 30
    }
}
