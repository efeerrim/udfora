# SPDX-License-Identifier: GPL-3.0-or-later
# Embedded by udfora-platform. The tests use an in-memory root on every OS.
function Set-UdforaExplorerMenu($hkcu) {
    $ErrorActionPreference = 'Stop'
    if (-not $env:UDFORA_MENU_EXT -or -not $env:UDFORA_MENU_CONVERT_ARGS -or
        -not $env:UDFORA_MENU_OPEN_ARGS) { return 2 }
    $classes = 'Software\Classes\SystemFileAssociations\.'
    $owner = 'io.github.udfora.menu.v1'
    $extensions = $env:UDFORA_MENU_EXT.Split(' ')
    $variants = @(
        @{ Name = 'UdforaConvert'; Title = $env:UDFORA_MENU_CONVERT_TITLE; Flags = $env:UDFORA_MENU_CONVERT_ARGS },
        @{ Name = 'UdforaConvertOpen'; Title = $env:UDFORA_MENU_OPEN_TITLE; Flags = $env:UDFORA_MENU_OPEN_ARGS }
    )
    $quote = [char]34
    $changes = @()
    # A codec-free update must also remove prior HEIC registrations if they belong to us.
    foreach ($ext in (($extensions + @('heic', 'heif')) | Sort-Object -Unique)) {
        if ($ext -cnotmatch '^[a-z0-9]+$') { return 2 }
        foreach ($verb in $variants) {
            $path = $classes + $ext + '\shell\' + $verb.Name
            $install = $env:UDFORA_MENU_EXE -and $extensions -contains $ext
            $current = $hkcu.OpenSubKey($path)
            if ($null -eq $current -and -not $install) { continue }
            if ($null -ne $current) {
                $cmd = $current.OpenSubKey('command')
                try {
                    # Phase 03 had no owner marker. Accept only the exact old command shape.
                    $legacy = $null -eq $current.GetValue('UdforaOwner')
                    $recognized = $legacy -or $current.GetValue('UdforaOwner') -ceq $owner
                    $recognized = $recognized -and $current.GetValue('') -is [string]
                    $recognized = $recognized -and $current.GetValue('MultiSelectModel') -ceq 'Document'
                    $recognized = $recognized -and $current.SubKeyCount -eq 1 -and $null -ne $cmd
                    $recognized = $recognized -and $cmd.SubKeyCount -eq 0 -and $cmd.ValueCount -eq 1
                    $recognized = $recognized -and $current.ValueCount -eq (2 + [int](-not $legacy))
                    $pattern = '^Q[^Q%]+Q convert --mode auto --lang (tr|en)'
                    if ($verb.Name -eq 'UdforaConvertOpen') { $pattern += ' --open' }
                    $pattern += ' --notify -- Q%1Q$'
                    $recognized = $recognized -and $cmd.GetValue('') -cmatch $pattern.Replace('Q', $quote)
                    if (-not $recognized) {
                        if ($install) { return 20 }
                        continue
                    }
                } finally {
                    if ($null -ne $cmd) { $cmd.Dispose() }
                    $current.Dispose()
                }
            }
            $changes += @{ Path = $path; Install = $install; Verb = $verb }
        }
    }

    # Check the entire selection before changing even one verb.
    if ($changes.Count -eq 0) { return 10 }
    foreach ($entry in $changes) {
        if ($entry.Install) {
            $key = $hkcu.CreateSubKey($entry.Path)
            try {
                $key.SetValue('', $entry.Verb.Title)
                $key.SetValue('UdforaOwner', $owner)
                $key.SetValue('MultiSelectModel', 'Document')
                $command = $key.CreateSubKey('command')
                try {
                    $line = '{0}{1}{0} {2} {0}%1{0}' -f $quote, $env:UDFORA_MENU_EXE, $entry.Verb.Flags
                    $command.SetValue('', $line)
                    if ($key.GetValue('') -cne $entry.Verb.Title -or
                        $key.GetValue('UdforaOwner') -cne $owner -or
                        $key.GetValue('MultiSelectModel') -cne 'Document' -or
                        $command.GetValue('') -cne $line) { return 30 }
                } finally { $command.Dispose() }
            } finally { $key.Dispose() }
        } else {
            $hkcu.DeleteSubKey($entry.Path + '\command', $false)
            $hkcu.DeleteSubKey($entry.Path, $false)
            $remaining = $hkcu.OpenSubKey($entry.Path)
            if ($null -ne $remaining) {
                $remaining.Dispose()
                return 30
            }
        }
    }
    return 0
}
