# SPDX-License-Identifier: GPL-3.0-or-later
# Exercise the exact embedded routine without opening a registry hive or launching Udfora.
$ErrorActionPreference = 'Stop'
foreach ($file in Get-ChildItem -LiteralPath $PSScriptRoot -Filter '*.ps1') {
    $errorsFound = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile(
        $file.FullName, [ref]$null, [ref]$errorsFound
    )
    if ($errorsFound) { throw $errorsFound }
}
. (Join-Path $PSScriptRoot 'registry.ps1')

class MemoryKey {
    [hashtable]$children = @{}
    [hashtable]$values = @{}
    [int]$SubKeyCount = 0
    [int]$ValueCount = 0
    [bool]$DropWrite = $false

    [void] Dispose() {}
    [object] GetValue([string]$name) { return $this.values[$name] }
    [void] SetValue([string]$name, [string]$value) {
        if ($this.DropWrite) { $this.DropWrite = $false; return }
        $this.values[$name] = $value
        $this.ValueCount = $this.values.Count
    }
    [MemoryKey] OpenSubKey([string]$path) { return $this.children[$path] }
    [MemoryKey] CreateSubKey([string]$path) {
        if (-not $this.children.ContainsKey($path)) { $this.children[$path] = [MemoryKey]::new() }
        $this.SubKeyCount = $this.children.Count
        return $this.children[$path]
    }
    [void] DeleteSubKey([string]$path, [bool]$required) {
        if ($path.EndsWith('\command')) {
            $this.OpenSubKey($path.Substring(0, $path.Length - 8)).DeleteSubKey('command', $required)
            return
        }
        if ($this.OpenSubKey($path).SubKeyCount) { throw 'Refuse recursive delete' }
        $this.children.Remove($path)
        $this.SubKeyCount = $this.children.Count
    }
}

$root = [MemoryKey]::new()
$env:UDFORA_MENU_EXE = 'C:\Kullanıcılar\Çağrı & Çiğdem\O''Hara $(Test)\udfora.exe'
$env:UDFORA_MENU_EXT = 'pdf heic docx'
$env:UDFORA_MENU_CONVERT_TITLE = "UDF'ye dönüştür"
$env:UDFORA_MENU_OPEN_TITLE = "UDF'ye dönüştür ve aç"
$env:UDFORA_MENU_CONVERT_ARGS = 'convert --mode auto --lang tr --notify --'
$env:UDFORA_MENU_OPEN_ARGS = 'convert --mode auto --lang tr --open --notify --'
$pdf = 'Software\Classes\SystemFileAssociations\.pdf\shell\UdforaConvert'
$other = 'Software\Classes\SystemFileAssociations\.docx\shell\UdforaConvertOpen'

if ((Set-UdforaExplorerMenu $root) -ne 0 -or $root.SubKeyCount -ne 6) { throw 'Initial installation' }
$key = $root.OpenSubKey($pdf)
if ($key.GetValue('') -cne $env:UDFORA_MENU_CONVERT_TITLE) { throw 'Unicode label' }
$expected = '"{0}" convert --mode auto --lang tr --open --notify -- "%1"' -f $env:UDFORA_MENU_EXE
if ($root.OpenSubKey($other).OpenSubKey('command').GetValue('') -cne $expected) {
    throw 'Quoted Windows command'
}
# Upgrade from a previous language and the old marker-free format.
$key.values.Remove('UdforaOwner')
$key.ValueCount--
$env:UDFORA_MENU_EXT = 'pdf docx'
$env:UDFORA_MENU_CONVERT_TITLE = 'Convert to UDF'
$env:UDFORA_MENU_CONVERT_ARGS = 'convert --mode auto --lang en --notify --'
if ((Set-UdforaExplorerMenu $root) -ne 0 -or $root.SubKeyCount -ne 4) { throw 'Upgrade / codec removal' }
if ($key.GetValue('') -cne 'Convert to UDF' -or -not $key.GetValue('UdforaOwner')) { throw 'Legacy update' }
# A helper that reports success without applying a change must fail verification.
$key.DropWrite = $true
$env:UDFORA_MENU_CONVERT_TITLE = 'new title'
if ((Set-UdforaExplorerMenu $root) -ne 30) { throw 'Missing write verification' }
# Later conflict must leave the entire earlier selection unchanged.
$root.OpenSubKey($other).SetValue('UserNote', 'keep')
$env:UDFORA_MENU_CONVERT_TITLE = 'changed'
if ((Set-UdforaExplorerMenu $root) -ne 20 -or $key.GetValue('') -cne 'Convert to UDF') {
    throw 'Foreign key preflight'
}
$env:UDFORA_MENU_EXE = ''
foreach ($expectedExit in 0, 10) {
    if ((Set-UdforaExplorerMenu $root) -ne $expectedExit -or $root.SubKeyCount -ne 1 -or
        $root.OpenSubKey($other).GetValue('UserNote') -cne 'keep') { throw 'Safe removal' }
}
'In-memory checks passed. No Windows registry was accessed.'
