# SPDX-License-Identifier: Apache-2.0
# Inside a session: marks where prompts and commands start and end (OSC 133) and which folder the
# shell is in (OSC 7), so that the phone can follow. Nothing that you see changes.

# Asked like this, because a profile may have made it an error to read what isn't set.
if ($ExecutionContext.SessionState.PSVariable.GetValue('global:__kr')) { return }
# Windows PowerShell doesn't get into a folder with [ ] in its name when it starts, and is in its own.
if ("$PWD" -eq $PSHOME) { Set-Location -LiteralPath ([Environment]::CurrentDirectory) }
if (-not $function:PSConsoleHostReadLine) { Import-Module PSReadLine -ErrorAction Ignore }
if (-not $function:PSConsoleHostReadLine) { return }

# A shell started inside this one finds it set, and hands nothing over as the session's own.
if ("$env:KR_SHELL" -notlike "$($env:KR_SESSION):*") { $env:KR_SHELL = "$($env:KR_SESSION):$PID" }

$global:__kr = @{
    Kr = {kr}; Root = {root}
    # Each program that some variables are hidden from, with these behind it as `NAME=value`.
    Hides = @(& { $args } {hides})
    Read = $function:PSConsoleHostReadLine; Prompt = $null; Ran = $false; Folder = ''
    Aside = $null; Stood = $null; Cursor = 0; Back = $false; Kept = $null
    # What is there before the person's profile runs, which is not theirs.
    Aliases = [Collections.Generic.HashSet[string]]::new([string[]]@((Get-Alias).Name))
    Functions = [Collections.Generic.HashSet[string]]::new([string[]]@((Get-ChildItem Function:).Name))
}

# The aliases and functions of the person's profile, for buttons on the phone. It doesn't wait.
function global:__kr_aliases {
    $said = @(
        Get-Alias | Where-Object { -not $_.Source -and -not $global:__kr.Aliases.Contains($_.Name) } |
            ForEach-Object { $_.Name; $_.Definition }
        Get-ChildItem Function: | Where-Object {
            -not $_.Source -and $_.Name -notlike '__kr*' -and -not $global:__kr.Functions.Contains($_.Name)
        } | ForEach-Object {
            # One that hands none of its words on is ended with a comment, which takes them.
            $takes = $_.Definition -match '[$@](args|input|_|psboundparameters)\b|\bparam\b'
            $_.Name; if ($takes) { $_.Definition } else { "$($_.Definition) #" }
        }
    )
    try {
        $history = (Get-PSReadLineOption).HistorySavePath
        $inner = if ($env:KR_SHELL -ne "$($env:KR_SESSION):$PID") { ' inner' }
        $start = New-Object Diagnostics.ProcessStartInfo $global:__kr.Kr, "aliases powershell `"$history`"$inner"
        $start.UseShellExecute = $false
        $start.RedirectStandardInput = $true
        $start.RedirectStandardOutput = $true
        $start.RedirectStandardError = $true
        $hand = [Diagnostics.Process]::Start($start)
        $bytes = [Text.Encoding]::UTF8.GetBytes((($said | ForEach-Object { "$_`0" }) -join ''))
        $hand.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length)
        $hand.StandardInput.Close()
    } catch {}
}

# With nothing for a value it is gone.
function global:__kr_set([string]$name, [string]$value) {
    # PowerShell makes "" of $null here, which newer ones keep as a value.
    [Environment]::SetEnvironmentVariable($name, $(if ($value) { $value } else { [NullString]::Value }))
}

# An agent doesn't get the settings of what would ask on the phone what KalaReach asks already.
# Only for this command: at the next prompt the shell has what it had.
function global:__kr_quiet([string]$line) {
    # While KalaReach is off, they stay.
    if (-not $global:__kr.Hides -or [IO.File]::Exists("$($global:__kr.Root)\off")) { return }
    # An alias or a function of the person's may be what starts it.
    $first = $line.Trim() -split '\s+' | Select-Object -First 1
    # With no name, `Alias:\` would be all of them.
    $own = if ($first) { Get-Item -LiteralPath "Alias:\$first", "Function:\$first" -ErrorAction Ignore }
    if ($own) {
        # An alias of a function says only the function's name, so that is read too.
        $said = $own | ForEach-Object {
            $_.Definition
            if ($_.CommandType -eq 'Alias' -and $_.ResolvedCommand) { $_.ResolvedCommand.Definition }
        }
        $line = "$line $($said -join ' ')"
    }
    $before, $after = '(^|[\s;&|(\\/"''])', '(\.exe|\.cmd|\.ps1)?($|[\s;&|)"''])'
    $found, $kept = $false, @{}
    foreach ($one in $global:__kr.Hides) {
        if ($one -notlike '*=*') {
            $found = $line -match "$before$([regex]::Escape($one))$after"
            continue
        }
        $name, $value = $one -split '=', 2
        if (-not $found -or $kept.ContainsKey($name)) { continue }
        $kept[$name] = [Environment]::GetEnvironmentVariable($name)
        __kr_set $name $value
    }
    if ($kept.Count) { $global:__kr.Kept = $kept }
}

function global:__kr_restore {
    if (-not $global:__kr.Kept) { return }
    foreach ($name in $global:__kr.Kept.Keys) {
        __kr_set $name $global:__kr.Kept[$name]
    }
    $global:__kr.Kept = $null
}

function global:__kr_mark([string]$mark) { "$([char]27)]$mark$([char]7)" }

# kr's own codex comes first, so that it is connected however it is started.
function global:__kr_path {
    $shims = "$($global:__kr.Root)\shims"
    $parts = $env:Path.Split(';')
    if ($parts[0] -ne $shims -and [IO.Directory]::Exists($shims)) {
        $env:Path = (@($shims) + @($parts | Where-Object { $_ -ne $shims })) -join ';'
    }
}

# The mark for the folder, when it is another one than before.
function global:__kr_folder {
    $at = $ExecutionContext.SessionState.Path.CurrentLocation
    if ($at.Provider.Name -ne 'FileSystem' -or $at.ProviderPath -ceq $global:__kr.Folder) { return }
    $global:__kr.Folder = $at.ProviderPath
    $parts = $at.ProviderPath.Split('\') | ForEach-Object { [Uri]::EscapeDataString($_) }
    __kr_mark "7;file://$env:COMPUTERNAME/$($parts -join '/')"
}

# At the first line that is read: everything in the person's profile has run, so it is their
# prompt that is wrapped and their key bindings that are added to.
function global:__kr_hook {
    $global:__kr.Prompt = $function:prompt
    function global:prompt {
        $ok = $global:?
        # Until a program has run there is none, which would be an error where the person's profile is
        # strict (Set-StrictMode), and PowerShell would show `PS>` for their prompt.
        $code = $ExecutionContext.SessionState.PSVariable.GetValue('global:LASTEXITCODE')
        __kr_restore
        $marks = ''
        if ($global:__kr.Ran) {
            $global:__kr.Ran = $false
            # A program's exit code, or 1 for what PowerShell itself calls a failure.
            $exit = if ($ok) { 0 } elseif ($code) { $code } else { 1 }
            # What Windows says of a program that Ctrl+C ended. Everywhere else that is 130.
            if ($exit -eq -1073741510) { $exit = 130 }
            $marks = __kr_mark "133;D;$exit;aid=$env:KR_SESSION"
        }
        __kr_path
        # Written before their prompt runs, which may write some of itself.
        [Console]::Write("$marks$(__kr_folder)$(__kr_mark "133;A;aid=$env:KR_SESSION")")
        # It may show whether the last command worked.
        if (-not $ok) { Write-Error 'kr' -ErrorAction Ignore }
        $text = & $global:__kr.Prompt
        "$($text -join '')$(__kr_mark "133;B;aid=$env:KR_SESSION;aside=1;wipe=1")"
    }

    # The phone sends this key, which no keyboard has, before a command of its own.
    $aside = {
        $line = $null
        $cursor = $null
        [Microsoft.PowerShell.PSConsoleReadLine]::GetBufferState([ref]$line, [ref]$cursor)
        if ($line) {
            $global:__kr.Aside = $line
            $global:__kr.Cursor = $cursor
            [Microsoft.PowerShell.PSConsoleReadLine]::RevertLine()
        }
        # One that hasn't come back yet waits for the prompt after this.
        $global:__kr.Back = $false
        # What comes behind it is typed letter by letter, so vi keys must not be left where letters
        # are commands.
        if ((Get-PSReadLineOption).EditMode -eq 'Vi') {
            [Microsoft.PowerShell.PSConsoleReadLine]::ViInsertMode()
        }
        # kr types it only once this has said that nothing else stands there.
        [Console]::Write((__kr_mark "133;S;aid=$env:KR_SESSION"))
    }
    # And this one after a Stop: PowerShell may have read the start of a line that the Stop took back.
    # It throws away what was typed since a line from before came back.
    $wipe = {
        [Microsoft.PowerShell.PSConsoleReadLine]::RevertLine()
        if ((Get-PSReadLineOption).EditMode -eq 'Vi') {
            [Microsoft.PowerShell.PSConsoleReadLine]::ViInsertMode()
        }
        if ($global:__kr.Stood) {
            [Microsoft.PowerShell.PSConsoleReadLine]::Insert($global:__kr.Stood)
            [Microsoft.PowerShell.PSConsoleReadLine]::SetCursorPosition($global:__kr.Cursor)
        }
        [Console]::Write((__kr_mark "133;W;aid=$env:KR_SESSION"))
    }
    foreach ($key in @(@('F24', $aside), @('F23', $wipe))) {
        Set-PSReadLineKeyHandler -Chord $key[0] -ScriptBlock $key[1]
        switch ((Get-PSReadLineOption).EditMode) {
            Vi { Set-PSReadLineKeyHandler -Chord $key[0] -ViMode Command -ScriptBlock $key[1] }
            # There a lone Esc waits for the key after it.
            Emacs { Set-PSReadLineKeyHandler -Chord "Escape,$($key[0])" -ScriptBlock $key[1] }
        }
    }
    # The line comes back at the next prompt, once that one waits for keys. Without -SupportEvent it
    # would be a job that `Get-Job | Wait-Job` waits for forever.
    $null = Register-EngineEvent -SourceIdentifier PowerShell.OnIdle -SupportEvent -Action {
        if ($global:__kr.Back) {
            $global:__kr.Back = $false
            [Microsoft.PowerShell.PSConsoleReadLine]::Insert($global:__kr.Aside)
            [Microsoft.PowerShell.PSConsoleReadLine]::SetCursorPosition($global:__kr.Cursor)
            $global:__kr.Stood = $global:__kr.Aside
            $global:__kr.Aside = $null
        }
    }

    # Where installed programs are found from.
    $file = "$($global:__kr.Root)\path"
    try {
        if ($env:KR_SHELL -ne "$($env:KR_SESSION):$PID") {
        } elseif (-not [IO.File]::Exists($file) -or [IO.File]::ReadAllText($file) -cne $env:Path) {
            [IO.File]::WriteAllText($file, $env:Path)
        }
    } catch {}

    __kr_aliases
    __kr_path

    # This prompt is drawn already.
    [Console]::Write("$(__kr_folder)$(__kr_mark "133;B;aid=$env:KR_SESSION;aside=1;wipe=1")")
}

function global:PSConsoleHostReadLine {
    $ok = $?
    if ($function:__kr_hook) {
        __kr_hook
        Remove-Item function:__kr_hook
    }
    $global:__kr.Back = $null -ne $global:__kr.Aside
    $global:__kr.Stood = $null
    # PSReadLine shows whether the last command worked.
    if (-not $ok) { Write-Error 'kr' -ErrorAction Ignore }
    $line = & $global:__kr.Read
    if ("$line".Trim()) {
        $global:__kr.Ran = $true
        $text = "$line"
        if ($text.Length -gt 4000) { $text = $text.Substring(0, 4000) }
        [Console]::Write((__kr_mark "133;C;cmdline_url=$([Uri]::EscapeDataString($text));aid=$env:KR_SESSION"))
        __kr_quiet "$line"
    }
    $line
}
