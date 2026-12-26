# SPDX-License-Identifier: GPL-3.0-or-later
# Native smoke test. Use only in a clean, disposable Windows profile.
param(
    [Parameter(Mandatory=$true)][string]$Setup,
    [switch]$DisposableProfile
)
$ErrorActionPreference = 'Stop'
if (-not $DisposableProfile -or $env:OS -ne 'Windows_NT' -or -not [Environment]::Is64BitProcess) {
    throw 'Requires a disposable 64-bit Windows test session and -DisposableProfile.'
}
$installer = (Resolve-Path -LiteralPath $Setup).ProviderPath
$folder = Join-Path $env:LOCALAPPDATA 'Programs\Udfora'
$cli = Join-Path $folder 'udfora.exe'
$uninstall = Join-Path $folder 'Uninstall.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Udfora.lnk'
$arp = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\io.github.udfora'
$classes = 'HKCU:\Software\Classes\SystemFileAssociations'
foreach ($path in $folder, "$folder.next", "$folder.previous", $shortcut, $arp, (Join-Path $env:LOCALAPPDATA 'Udfora')) {
    if (Test-Path -LiteralPath $path) { throw 'Existing Udfora installation or data. Use a clean test profile.' }
}

function Get-UdforaVerbs {
    if (Test-Path -LiteralPath $classes) {
        foreach ($type in Get-ChildItem -LiteralPath $classes) {
            foreach ($name in 'UdforaConvert', 'UdforaConvertOpen') {
                $path = Join-Path $type.PSPath "shell\$name"
                if (Test-Path -LiteralPath $path) { $path }
            }
        }
    }
}

function Invoke-UdforaSetup([string]$Program, [string[]]$Arguments = @('/S')) {
    $process = Start-Process -FilePath $Program -ArgumentList $Arguments -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw 'Installer operation failed.' }
}

if (Get-UdforaVerbs) { throw 'Foreign or previous verbs found. Use an empty test account.' }
$installed = $false
$note = Join-Path $folder 'keep.txt'
try {
    foreach ($phase in 'clean install', 'repeat install') {
        Invoke-UdforaSetup $installer
        if ((Get-Item -LiteralPath $arp).GetValue('InstallLocation') -ine $folder) {
            throw 'Unexpected installation location.'
        }
        $installed = $true
        foreach ($file in 'udfora.exe', 'udfora-desktop.exe', 'udfora.ico', 'LICENSE.txt', 'licenses.zip', 'Uninstall.exe') {
            if (-not (Test-Path -LiteralPath (Join-Path $folder $file) -PathType Leaf)) {
                throw "Missing $file after $phase"
            }
        }
        if (-not (Test-Path -LiteralPath $shortcut -PathType Leaf) -or
            (Test-Path -LiteralPath "$folder.next") -or (Test-Path -LiteralPath "$folder.previous")) {
            throw "Check shortcut or staging after $phase"
        }
        $inventory = & $cli --json formats | ConvertFrom-Json
        $extensions = @($inventory.formats | ForEach-Object { $_.extensions })
        $verbs = @(Get-UdforaVerbs)
        if ($extensions.Count -eq 0 -or $verbs.Count -ne 2 * $extensions.Count) {
            throw 'Menu count disagrees with CLI format inventory.'
        }
        foreach ($extension in $extensions) {
            foreach ($variant in 'UdforaConvert', 'UdforaConvertOpen') {
                if (-not (Test-Path -LiteralPath "$classes\.$extension\shell\$variant")) {
                    throw "Missing $variant registration for $extension."
                }
            }
        }
        foreach ($verb in $verbs) {
            if ($verb -match '\\\.(udf|heic|heif)\\') { throw 'Unexpected format in codec-free setup.' }
            $key = Get-Item -LiteralPath $verb
            $line = (Get-Item -LiteralPath (Join-Path $verb 'command')).GetValue('')
            if ($key.GetValue('UdforaOwner') -cne 'io.github.udfora.menu.v1' -or
                $key.GetValue('MultiSelectModel') -cne 'Document' -or
                -not $line.StartsWith(('"{0}" convert --mode auto --lang ' -f $cli)) -or
                $line.Contains(' --open ') -ne $verb.EndsWith('UdforaConvertOpen') -or
                -not $line.EndsWith(' --notify -- "%1"')) { throw 'Unexpected Explorer command.' }
        }
    }
    & (Join-Path $PSScriptRoot 'test-conversion.ps1') -Cli $cli
    & $cli --lang tr menu install
    if ($LASTEXITCODE -ne 0 -or
        (Get-Item -LiteralPath "$classes\.pdf\shell\UdforaConvert").GetValue('') -cne "UDF'ye dönüştür") {
        throw 'Turkish label update failed.'
    }
    New-Item -Path $note -ItemType File -Value 'preserve' -ErrorAction Stop | Out-Null
    $conflict = Start-Process -FilePath $installer -ArgumentList '/S' -Wait -PassThru
    if ($conflict.ExitCode -eq 0 -or [IO.File]::ReadAllText($note) -cne 'preserve' -or
        (Test-Path -LiteralPath "$folder.previous")) {
        throw 'Update should leave unrelated files in place and stop.'
    }
} finally {
    if ($installed -and (Test-Path -LiteralPath $uninstall -PathType Leaf)) {
        Invoke-UdforaSetup $uninstall
    }
}
foreach ($path in $shortcut, $arp, $cli, $uninstall) {
    if (Test-Path -LiteralPath $path) { throw 'Uninstall left a registration or executable.' }
}
if (Get-UdforaVerbs) { throw 'Uninstall left Explorer commands.' }
if ([IO.File]::ReadAllText($note) -cne 'preserve') { throw 'Unrelated file changed.' }
[IO.File]::Delete($note)
[IO.Directory]::Delete($folder, $false)
try {
    Invoke-UdforaSetup $installer @('/S', '/NOEXPLORER')
    Invoke-UdforaSetup $installer
    if (-not (Test-Path -LiteralPath $cli) -or (Get-UdforaVerbs)) {
        throw 'Setup should preserve an opt-out across updates.'
    }
} finally {
    if (Test-Path -LiteralPath $uninstall -PathType Leaf) { Invoke-UdforaSetup $uninstall }
}
if ((Test-Path -LiteralPath $folder) -or (Test-Path -LiteralPath $arp) -or (Test-Path -LiteralPath $shortcut)) {
    throw 'Menu-free uninstall left package files or registrations.'
}
'Native installer, update, opt-out and removal passed. Test Explorer interaction separately.'
