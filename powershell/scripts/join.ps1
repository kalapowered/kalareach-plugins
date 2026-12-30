# SPDX-License-Identifier: Apache-2.0
# Asks kr for a session and shows it in this window, unless kr says that it is one to be left alone,
# or KR_OFF is set.

# "dumb" can't draw. Most windows of Windows have no TERM at all.
if ($env:KR_OFF -or $env:TERM -eq 'dumb') { return }
# Windows of programs that kr leaves alone, by the rules that it has too: nothing starts there, and
# nothing waits.
foreach ($rule in @(& { $args } {inside})) {
    $name, $wanted = $rule -split '=', 2
    if (-not $wanted) { $wanted = '?*' }
    if ([Environment]::GetEnvironmentVariable($name) -like $wanted) { return }
}

$gone = 'KalaReach did not start. This is a normal terminal.'
$shell = [Diagnostics.Process]::GetCurrentProcess().MainModule.FileName
$at = (Get-Location -PSProvider FileSystem).ProviderPath

# The shell keeps the time: a program that hangs can't.
$ask = New-Object Diagnostics.ProcessStartInfo $kr, "new --shell `"$shell`""
$ask.UseShellExecute = $false
$ask.WorkingDirectory = $at
$ask.RedirectStandardOutput = $true
$ask.StandardOutputEncoding = New-Object Text.UTF8Encoding $false
try {
    $asked = [Diagnostics.Process]::Start($ask)
    if (-not $asked.WaitForExit(1500)) {
        # Just after signing in everything is slow, and then it gets up to ten seconds, with a word
        # about it. The desktop came up when the person signed in.
        $desktop = [Diagnostics.Process]::GetProcessesByName('explorer') |
            Where-Object { $_.SessionId -eq $asked.SessionId } | Sort-Object StartTime |
            Select-Object -First 1
        if ($desktop -and ([DateTime]::Now - $desktop.StartTime).TotalMinutes -lt 3) {
            Write-Host -NoNewline 'Starting KalaReach ...'
            $null = $asked.WaitForExit(8500)
            Write-Host -NoNewline "`r                      `r"
        }
    }
    # A child of its own can keep the output open after it has ended.
    $line = if ($asked.HasExited) { $asked.StandardOutput.ReadLineAsync() }
    if (-not $line -or -not $line.Wait(500)) {
        # With nobody left to hear it, a late kr ends the session that it still starts. It gets a
        # moment for that: one that hangs mustn't stay at the keyboard.
        if (-not $line) { $asked.StandardOutput.Close() }
        if (-not $asked.WaitForExit(2000)) { try { $asked.Kill() } catch {} }
        Write-Host $gone
        return
    }
    $session = "$($line.Result)"
} catch {
    Write-Host $gone
    return
}
if ($session -eq '-') { return }
# Not a name: kr said why, or said nothing at all.
if ($session -cnotmatch '^[2-9a-hjkmnp-z]{6}$') {
    Write-Host $(if ($session) { $session } else { $gone })
    return
}
# The window is kr's from here and ends as the session does, unless kr gives it back.
$show = New-Object Diagnostics.ProcessStartInfo $kr, "window $session --back `"$shell`""
$show.UseShellExecute = $false
$show.WorkingDirectory = $at
try {
    $shown = [Diagnostics.Process]::Start($show)
    $shown.WaitForExit()
} catch {
    Write-Host $gone
    return
}
if ($shown.ExitCode -ne 199) {
    $Host.SetShouldExit($shown.ExitCode)
    exit $shown.ExitCode
}
