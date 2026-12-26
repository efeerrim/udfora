# SPDX-License-Identifier: GPL-3.0-or-later
# Local synthetic exercise. No Explorer, registry, association, signature or desktop changes.
param(
    [Parameter(Mandatory=$true)][string]$Cli,
    [switch]$LongPath
)
$ErrorActionPreference = 'Stop'
if ($LongPath -and $PSVersionTable.PSVersion.Major -lt 7) {
    throw 'Use PowerShell 7 for the optional long-path exercise. Leave system policy unchanged.'
}
$exe = (Get-Item -LiteralPath $Cli -ErrorAction Stop).FullName
$root = Join-Path ([IO.Path]::GetTempPath()) ('udfora-' + [Guid]::NewGuid().ToString('N'))
$dir = $root
if ($LongPath) {
    while ($dir.Length -lt 275) { $dir = Join-Path $dir 'Ölçü uzun dosya yolu 0123456789' }
}
# Reference UDFs produced with the same default Auto command, including the final LF.
$lines = @("İzmir Çığ 72.8 mg/dL`n", "77.7 mg/dL`n")
$hashes = @(
    'a0be3cbe56963baa14d171aaf8ae05ffb9e2bc02f2311dfce82630b4204d62f0'
    'db852cddd471f2a0a528558fc995fdfb2402e14f58d136a766daccfbc8adffab'
)
$names = @('01 ölçü & yargı %F.txt', '-İkinci [örnek] ğüşı.txt')
$inputs = @($names | ForEach-Object { Join-Path $dir $_ })
$utf8 = [Text.UTF8Encoding]::new($false)
$null = New-Item -ItemType Directory -Path $root
try {
    $null = [IO.Directory]::CreateDirectory($dir)
    foreach ($i in 0,1) { [IO.File]::WriteAllText($inputs[$i], $lines[$i], $utf8) }
    $json = & $exe --lang en --json convert -- @inputs
    if ($LASTEXITCODE -ne 0) { throw 'Batch conversion failed.' }
    $report = ($json -join "`n") | ConvertFrom-Json
    if ($report.files.Count -ne 2 -or $report.exit_code -ne 0) { throw 'Missing result.' }
    foreach ($item in $report.files) {
        if ($item.mode -ne 'editable' -or $item.status -ne 'converted' -or
            $item.validation.has_structure_error -ne $false -or
            $item.validation.has_security_error -ne $false -or
            $item.validation.has_fidelity_error -ne $false) { throw 'Unexpected conversion decision.' }
    }
    # Reusing the first name must fail and leave the bytes untouched.
    $null = & $exe --lang en --json convert -- $inputs[0]
    if ($LASTEXITCODE -ne 4) { throw 'Name conflict was not reported.' }
    foreach ($i in 0,1) {
        $output = [IO.Path]::ChangeExtension($inputs[$i], '.udf')
        if ([IO.File]::ReadAllText($inputs[$i], $utf8) -cne $lines[$i] -or
            (Get-FileHash -Algorithm SHA256 -LiteralPath $output).Hash -ne $hashes[$i]) {
            throw 'Source or UDF mismatch. Inspect the reference before changing the expectation.'
        }
        $null = & $exe --json validate $output
        if ($LASTEXITCODE -ne 0) { throw 'Structural validation failed.' }
    }
    if ([IO.Directory]::GetFiles($dir).Length -ne 4) { throw 'Unexpected output files.' }
    Write-Output "CLI only. Two source texts, exact UDFs, Auto and collision passed. Long path requested = $LongPath."
} finally {
    Remove-Item -LiteralPath $root -Recurse -Force
}
