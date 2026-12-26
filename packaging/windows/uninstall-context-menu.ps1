# SPDX-License-Identifier: GPL-3.0-or-later
# The CLI owns validation and per-user registry updates.
param(
    [string]$Program = (Join-Path $env:LOCALAPPDATA 'Programs\Udfora\udfora.exe'),
    [ValidateSet('tr', 'en')][string]$Language = 'tr'
)
$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $Program -PathType Leaf)) {
    Write-Error 'udfora.exe bulunamadı / udfora.exe was not found.'
    exit 1
}
$full = (Resolve-Path -LiteralPath $Program).ProviderPath
& $full --lang $Language menu uninstall
exit $LASTEXITCODE
