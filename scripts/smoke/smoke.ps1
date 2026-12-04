# Release smoke test for the nodh CLI on Windows (GO_LIVE 9.19). It also runs under
# PowerShell 7 on macOS and Linux. Same steps and checks as smoke.sh.
#
#   pwsh scripts/smoke/smoke.ps1 -Drive E:\ [-Files 2000] [-Keep] [-Unplug]
#
# Safety:
#   - It uses its own catalog (NODH_INDEX_DIR), so your real Flows are not touched.
#   - It writes only to a new folder `nodh-smoke-<time>` inside -Drive, and to a new
#     work folder in your home folder. It deletes both at the end unless you pass -Keep
#     or a check fails. It never writes anywhere else.
#   - delete-source runs, but removes nothing: every test file is verified today.
#
# $env:NODH_BIN selects the binary (default: `nodh` on PATH).
# Exit status: 0 when every check passed, 1 when one failed.
param(
    [Parameter(Mandatory = $true)][string]$Drive,
    [int]$Files = 2000,
    [switch]$Keep,
    [switch]$Unplug
)
$ErrorActionPreference = 'Stop'

$Nodh = if ($env:NODH_BIN) { $env:NODH_BIN } else { 'nodh' }
if (-not (Get-Command $Nodh -ErrorAction SilentlyContinue)) { Write-Error 'nodh not found (set NODH_BIN)'; exit 2 }
if (-not (Test-Path -LiteralPath $Drive -PathType Container)) { Write-Error "no such folder: $Drive"; exit 2 }

$OnWindows = [System.Runtime.InteropServices.RuntimeInformation]::IsOSPlatform([System.Runtime.InteropServices.OSPlatform]::Windows)
$Stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$Work = Join-Path $HOME "nodh-smoke-$Stamp"
$Dest = Join-Path $Drive "nodh-smoke-$Stamp"
$Src = Join-Path $Work 'src'
New-Item -ItemType Directory -Path $Work, $Dest, $Src | Out-Null
$env:NODH_INDEX_DIR = Join-Path $Work 'index'
$Log = Join-Path $Work 'smoke.log'

$script:Pass = 0
$script:Fail = 0
function Ok($what) { $script:Pass++; Write-Host "  ok    $what" }
function Bad($what) { $script:Fail++; Write-Host "  FAIL  $what" -ForegroundColor Red }
function Step($what) { Write-Host "`n== $what" }
# Runs nodh, logs the full output, and returns its exit status.
function Run([string[]]$NodhArgs) {
    Add-Content -LiteralPath $Log -Value "`$ nodh $($NodhArgs -join ' ')"
    $ErrorActionPreference = 'Continue'
    & $Nodh @NodhArgs *>> $Log
    return $LASTEXITCODE
}
function Expect([string]$What, [int]$Want, [string[]]$NodhArgs) {
    $got = Run $NodhArgs
    if ($got -eq $Want) { Ok $What } else { Bad "$What (exit $got, wanted $Want)" }
}
function New-RandomFile([string]$Path, [long]$Bytes) {
    $buf = New-Object byte[] ([Math]::Min($Bytes, 4MB))
    $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
    $fs = [System.IO.File]::Create($Path)
    try {
        $left = $Bytes
        while ($left -gt 0) {
            $n = [int][Math]::Min($left, $buf.Length)
            $rng.GetBytes($buf)
            $fs.Write($buf, 0, $n)
            $left -= $n
        }
    } finally { $fs.Dispose() }
}

try {
    Step 'setup'
    & $Nodh --version | Tee-Object -FilePath $Log -Append
    [System.Runtime.InteropServices.RuntimeInformation]::OSDescription | Tee-Object -FilePath $Log -Append
    Write-Host "drive folder: $Dest"
    Write-Host "work folder:  $Work"

    $trip = Join-Path $Src 'photos/2026/trip'
    $names = Join-Path $Src 'names'
    $docs = Join-Path $Src 'docs'
    $deep = Join-Path $docs 'deep/er/still'
    New-Item -ItemType Directory -Path $trip, $names, $deep | Out-Null
    for ($i = 0; $i -lt $Files; $i++) {
        New-RandomFile (Join-Path $trip "img_$i.raw") (1024 + ($i * 37) % 15000)
    }
    New-RandomFile (Join-Path $Src 'big.bin') 256MB
    New-Item -ItemType File -Path (Join-Path $Src 'empty.txt') | Out-Null
    Set-Content -LiteralPath (Join-Path $names 'café.txt') -Value 'café'
    Set-Content -LiteralPath (Join-Path $names '日本語.txt') -Value '日本'
    if (-not $OnWindows) {
        # Names Windows cannot hold. On Windows they come from a drive written on a Mac.
        Set-Content -LiteralPath (Join-Path $names 'a:b.txt') -Value 'colon'
        Set-Content -LiteralPath (Join-Path $names 'why?.txt') -Value 'question'
    }
    Set-Content -LiteralPath (Join-Path $docs 'original.txt') -Value 'linked'
    New-Item -ItemType HardLink -Path (Join-Path $docs 'hardlink.txt') -Target (Join-Path $docs 'original.txt') | Out-Null
    $haveSymlink = $true
    try {
        New-Item -ItemType SymbolicLink -Path (Join-Path $docs 'link.txt') -Target 'original.txt' -ErrorAction Stop | Out-Null
    } catch {
        $haveSymlink = $false
        Write-Host '  note  no symlink: Windows needs Developer Mode or admin for one'
    }
    Set-Content -LiteralPath (Join-Path $deep 'file.txt') -Value 'deep'
    Ok "test tree: $Files small files + 256 MiB file + special names"

    Step 'locations and flow'
    Expect 'location add source' 0 @('location', 'add', $Src, '--name', 'smoke-src')
    Expect 'location add destination' 0 @('location', 'add', $Dest, '--name', 'smoke-dst')
    Expect 'flow add' 0 @('flow', 'add', '--from', 'smoke-src', '--to', 'smoke-dst', '--name', 'smoke')
    Expect 'location ls' 0 @('location', 'ls')
    Expect 'flow show' 0 @('flow', 'show', 'smoke')

    Step 'backup, crash in the middle, resume'
    $proc = Start-Process -FilePath (Get-Command $Nodh).Source -ArgumentList 'backup', 'smoke' -PassThru -NoNewWindow `
        -RedirectStandardOutput (Join-Path $Work 'killed.out') -RedirectStandardError (Join-Path $Work 'killed.err')
    Start-Sleep -Seconds 2
    if (-not $proc.HasExited) {
        Stop-Process -Id $proc.Id -Force
        $proc.WaitForExit()
        Ok 'killed the first backup mid-copy'
    } else {
        Write-Host '  note  first backup finished before the kill; resume not tested'
    }
    Expect 'backup resumes and finishes' 0 @('backup', 'smoke')
    Expect 'status' 0 @('status', 'smoke')
    Expect 'verify after the first backup' 0 @('verify', 'smoke')

    if ($Unplug) {
        Step 'unplug test'
        New-RandomFile (Join-Path $Src 'big2.bin') 256MB
        Write-Host '  A backup starts now. Pull the drive out while it runs.'
        $got = Run @('backup', 'smoke')
        if ($got -ne 0) { Ok "backup reports the lost drive (exit $got)" } else { Bad 'backup did not notice the unplug' }
        Read-Host '  Plug the drive back in, wait until it shows up, then press Enter' | Out-Null
        Expect 'backup resumes after the drive is back' 0 @('backup', 'smoke')
        Expect 'verify after the unplug' 0 @('verify', 'smoke')
    }

    Step 'incremental runs'
    Expect 'no-change backup' 0 @('backup', 'smoke')
    Add-Content -LiteralPath (Join-Path $deep 'file.txt') -Value "changed $(Get-Date)"
    Expect 'backup after one change' 0 @('backup', 'smoke')
    Expect 'diff shows nothing left' 0 @('diff', 'smoke')
    Expect 'verify after the change' 0 @('verify', 'smoke')
    Expect 'find by name' 0 @('find', 'café')
    Expect 'ls' 0 @('ls', 'smoke')

    Step 'restore'
    $Restore = Join-Path $Work 'restore'
    Expect 'restore to a new folder' 0 @('restore', 'smoke', '--to', $Restore)
    $diffs = @()
    Get-ChildItem -LiteralPath $Src -Recurse -File | ForEach-Object {
        $rel = $_.FullName.Substring($Src.Length).TrimStart('\', '/')
        $other = Join-Path $Restore $rel
        if (-not (Test-Path -LiteralPath $other)) { $diffs += "missing: $rel" }
        elseif ((Get-FileHash -LiteralPath $_.FullName).Hash -ne (Get-FileHash -LiteralPath $other).Hash) { $diffs += "differs: $rel" }
    }
    if ($diffs.Count -eq 0) { Ok 'restored tree matches the source byte for byte' }
    else { $diffs | Add-Content -LiteralPath $Log; Bad "restored tree differs: $($diffs.Count) files (see $Log)" }
    if ($haveSymlink) {
        $link = Get-Item -LiteralPath (Join-Path $Restore 'docs/link.txt') -ErrorAction SilentlyContinue
        if ($link -and $link.LinkType -eq 'SymbolicLink') { Ok 'symlink restored as a symlink' } else { Bad 'symlink not restored as a symlink' }
    }

    Step 'delete-source keeps files verified less than a day ago'
    $TrashSrc = Join-Path $Work 'trash-src'
    New-Item -ItemType Directory -Path $TrashSrc | Out-Null
    1..3 | ForEach-Object { Set-Content -LiteralPath (Join-Path $TrashSrc "nodh-smoke-$_.txt") -Value "trash me $_ $Stamp" }
    Expect 'location add trash source' 0 @('location', 'add', $TrashSrc, '--name', 'smoke-trash-src')
    Expect 'flow add trash flow' 0 @('flow', 'add', '--from', 'smoke-trash-src', '--to', 'smoke-dst', '--name', 'smoke-trash')
    Expect 'backup the trash flow' 0 @('backup', 'smoke-trash')
    Expect 'verify the trash flow' 0 @('verify', 'smoke-trash')
    Expect '--older-than-days 0 is refused' 2 @('backup', 'smoke-trash', '--delete-source', 'trash', '--older-than-days', '0', '--yes')
    Expect 'backup with --delete-source trash' 0 @('backup', 'smoke-trash', '--delete-source', 'trash', '--older-than-days', '1', '--yes')
    $left = @(Get-ChildItem -LiteralPath $TrashSrc -File).Count
    if ($left -eq 3) { Ok 'files verified today stay in place' } else { Bad "only $left of 3 source files left" }

    Step 'forget'
    Expect 'flow rm smoke-trash' 0 @('flow', 'rm', 'smoke-trash')
    Expect 'flow rm smoke' 0 @('flow', 'rm', 'smoke')
    Expect 'location rm smoke-trash-src' 0 @('location', 'rm', 'smoke-trash-src')
    Expect 'location rm smoke-src' 0 @('location', 'rm', 'smoke-src')
    Expect 'location rm smoke-dst' 0 @('location', 'rm', 'smoke-dst')
    if (@(Get-ChildItem -LiteralPath $Dest -Force).Count -gt 0) { Ok 'backed-up files stay on the drive after forget' }
    else { Bad 'drive folder is empty after forget' }
} catch {
    Bad "script error: $_"
} finally {
    Write-Host "`n$($script:Pass) passed, $($script:Fail) failed. Full log: $Log"
    if ($script:Fail -gt 0) { $Keep = $true; Write-Host 'A check failed, so the work and drive folders are kept for a look.' }
    if ($Keep) {
        Write-Host "kept: $Work"; Write-Host "kept: $Dest"
    } else {
        foreach ($path in $Work, $Dest) {
            if ($OnWindows) {
                Remove-Item -LiteralPath $path -Recurse -Force
            } else {
                # Remove-Item fails on the `._` files macOS makes on FAT drives: they go
                # away with their partner file while it walks the tree. rm copes.
                rm -rf -- $path
            }
        }
    }
    Write-Host @'

Do these by hand (see scripts/smoke/CHECKLIST.md):
  - the same flow in the desktop app
  - nodh mcp from Claude Code, Claude Desktop and Cursor
  - open the drive on the other systems and check the names
  - the next-day delete-source test
'@
}
if ($script:Fail -gt 0) { exit 1 }
exit 0
