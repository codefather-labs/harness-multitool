# ============================================================================
# harness-multitool installer (Windows)
# ============================================================================
# Installs the harness, puts it on your PATH, runs the daemon as the Windows
# Service multitool-daemon (or a fallback logon Scheduled Task if UAC is
# declined), and sets Claude Code up for the harness (CON-162, CON-228).
#
#   irm https://harness-multitool.dev/install.ps1 | iex
#   irm <raw url>/install.ps1 | iex   the prebuilt multitool of the latest
#                                   GitHub Release, its SHA-256 checked; no
#                                   Rust (CON-195)
#   .\install.ps1 -Version 0.1.0-dev+f5bd7a9   that release instead
#   .\install.ps1 -FromSource       build a temporary clone of main
#   .\install.ps1 -Local            build this checkout (a Rust toolchain is needed)
#   .\install.ps1 -Local -NoBuild   install the build beside it: the unpacked
#                                   multitool-<version>-x86_64-pc-windows-msvc.zip
#                                   of a GitHub Release (CON-194)
#
# Speech to text is not installed here: it is chosen and downloaded in the
# harness's own settings, section Speech to text.
# ============================================================================
param(
    [switch]$Yes,
    [switch]$Local,
    [switch]$NoBuild,
    [switch]$FromSource,
    [string]$Version = '',
    [switch]$NoClaudeCode,
    [switch]$NoService,
    [switch]$NoAgentSetup,
    [switch]$Uninstall,
    [switch]$Help
)
$ErrorActionPreference = 'Stop'

$RepoUrl = 'https://github.com/codefather-labs/harness-multitool.git'
$OnWindows = ($env:OS -eq 'Windows_NT')
$LocalHome = if ($env:LOCALAPPDATA) { $env:LOCALAPPDATA } else { Join-Path $HOME '.local/share' }
$RoamingHome = if ($env:APPDATA) { $env:APPDATA } else { Join-Path $HOME '.config' }
$UserHome = if ($env:USERPROFILE) { $env:USERPROFILE } else { $HOME }
$DataHome = Join-Path $LocalHome 'harness-multitool'
$BinDir = Join-Path $DataHome 'bin'
$Exe = Join-Path $BinDir 'multitool.exe'
# The daemon's windowless launcher (CON-228): the task runs it, so no terminal window opens at logon.
$Launcher = Join-Path $BinDir 'multitool-daemon.exe'
# The harness's own data (sessions, journals, the daemon): the roaming AppData, as the dirs crate gives it.
$AppData = Join-Path $RoamingHome 'harness-multitool'
$ServiceName = 'multitool-daemon'
$TaskName = 'multitool-daemon'
$script:InstalledKind = 'none'
$ClaudeDir = Join-Path $UserHome '.claude'
$HookName = 'harness-selfcheck-reminder.ps1'
$HookPath = Join-Path (Join-Path $ClaudeDir 'hooks') $HookName
$HookCommand = "powershell -NoProfile -ExecutionPolicy Bypass -File `"$HookPath`""
$Manifest = Join-Path $DataHome 'installed-claude-files'

function Log-Info($m)  { Write-Host "[INFO] $m" -ForegroundColor Blue }
function Log-Ok($m)    { Write-Host "  [OK] $m" -ForegroundColor Green }
function Log-Warn($m)  { Write-Host "[WARN] $m" -ForegroundColor Yellow }
function Log-Error($m) { Write-Host "[ERROR] $m" -ForegroundColor Red }

if ($Help) {
    Write-Host @"
harness-multitool installer

USAGE:
  .\install.ps1 [OPTIONS]

OPTIONS:
  -Yes            Skip confirmation prompts
  -Version V      Install release V instead of the latest
  -FromSource     Build a clone of main instead of installing a release
  -Local          Build this checkout instead of installing a release
  -NoBuild        With -Local: install target\release\multitool.exe beside
                  this script, as a release's zip has it, without building
  -NoClaudeCode   Without Claude Code as an adapter
  -NoService      Do not run the daemon as a Windows Service (or logon task)
  -NoAgentSetup   Do not install Claude Code's rules and hook
  -Uninstall      Remove the binary, its PATH entry, the service/task and the
                  agent setup; keep your data and the backups
  -Help           Show this help

WHAT GETS INSTALLED:
  $Exe and $Launcher, with that folder on your user PATH
  the daemon as the Windows Service $ServiceName (or fallback Scheduled Task)
  $ClaudeDir\rules\project-journal.md and cognitive-self-check.md,
  the hook $HookPath, and its UserPromptSubmit entry in
  $ClaudeDir\settings.json; a file of yours that differs is kept beside it
  as <name>.before-multitool-<time> first
"@
    exit 0
}

function Remove-FromPath {
    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    if ($path) {
        $kept = ($path -split ';' | Where-Object { $_ -and $_ -ne $BinDir }) -join ';'
        [Environment]::SetEnvironmentVariable('Path', $kept, 'User')
    }
}

function Stamp { Get-Date -Format 'yyyyMMddHHmmss' }

# A native command run quietly, its exit code answered. Windows PowerShell 5.1 turns each stderr line
# of a native command whose output is redirected into an error, and with
# $ErrorActionPreference = 'Stop' that error ends the script: `multitool daemon --status` says
# "no daemon is running" on stderr when none runs, which stopped every first install there.
function Invoke-Quiet([scriptblock]$Command) {
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try { & $Command *> $null } catch { } finally { $ErrorActionPreference = $previous }
    $global:LASTEXITCODE
}

function Test-DaemonRuns { (Test-Path $Exe) -and ((Invoke-Quiet { & $Exe daemon --status }) -eq 0) }

# ---------------------------------------------------------------------------
# The daemon as the Windows Service multitool-daemon (CON-228, fallback task)
# ---------------------------------------------------------------------------
function Test-IsElevated {
    if (-not $OnWindows) { return $false }
    $id = [System.Security.Principal.WindowsIdentity]::GetCurrent()
    $p = New-Object System.Security.Principal.WindowsPrincipal($id)
    return $p.IsInRole([System.Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Get-CurrentUserSid {
    if (-not $OnWindows) { return '' }
    return [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
}

function Stop-RunningDaemon {
    if ($OnWindows) {
        if (Get-Service -Name $ServiceName -ErrorAction SilentlyContinue) {
            Log-Info "stopping the Windows Service $ServiceName before updating binaries"
            $null = Invoke-Quiet { sc.exe stop $ServiceName }
        }
        if (Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue) {
            Stop-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue
        }
    }
    if (Test-DaemonRuns) {
        Log-Info 'stopping the daemon that runs now, so the service runs the only one'
        $null = Invoke-Quiet { & $Exe daemon stop }
    }
    if ($OnWindows) {
        foreach ($i in 1..40) {
            $held = @(Get-Process -Name 'multitool', 'multitool-daemon' -ErrorAction SilentlyContinue)
            if ($held.Count -eq 0) { break }
            Start-Sleep -Milliseconds 250
        }
    }
}

function Register-FallbackTask {
    $action = if (Test-Path $Launcher) { New-ScheduledTaskAction -Execute $Launcher } else { New-ScheduledTaskAction -Execute $Exe -Argument 'daemon' }
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME
    $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1) -Hidden
    $principal = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive -RunLevel Limited
    Register-ScheduledTask -TaskName $TaskName -Action $action -Trigger $trigger -Settings $settings -Principal $principal -Description 'harness-multitool daemon' -Force | Out-Null
    Start-ScheduledTask -TaskName $TaskName
    $script:InstalledKind = 'task'
    Log-Ok "the daemon runs as the fallback Scheduled Task $TaskName, at your logon"
}

function Install-Service {
    if (-not $OnWindows) { Log-Warn 'not Windows: no Windows Service here'; return }
    Stop-RunningDaemon
    if (-not (Test-Path $Launcher)) {
        Log-Warn "no $Launcher in this bundle: falling back to the Scheduled Task $TaskName"
        Register-FallbackTask
        return
    }
    $sid = Get-CurrentUserSid
    $registered = $false
    if (Test-IsElevated) {
        try {
            $proc = Start-Process -FilePath $Launcher -ArgumentList @('--install-service', '--sid', $sid) -Wait -PassThru -ErrorAction Stop
            $registered = ($proc.ExitCode -eq 0)
        } catch {
            $registered = $false
        }
    } else {
        Log-Info "requesting UAC elevation to register the Windows Service $ServiceName for your account ($sid)"
        try {
            $proc = Start-Process -FilePath $Launcher -ArgumentList @('--install-service', '--sid', $sid) -Verb RunAs -Wait -PassThru -ErrorAction Stop
            $registered = ($proc.ExitCode -eq 0)
        } catch {
            $registered = $false
        }
    }
    if ($registered) {
        # Migrate off any legacy CON-228 Scheduled Task so two daemons never compete.
        if (Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue) {
            Stop-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue
            Unregister-ScheduledTask -TaskName $TaskName -Confirm:$false
            Log-Info "migrated off the legacy Scheduled Task $TaskName"
        }
        $script:InstalledKind = 'service'
        Log-Ok "the daemon runs as the Windows Service $ServiceName"
        return
    }
    Log-Warn "could not register the Windows Service $ServiceName (UAC declined or no administrator rights): falling back to the windowless Scheduled Task $TaskName"
    Register-FallbackTask
}

function Start-InBackground {
    Log-Warn 'no service: the daemon is started in the background, and does not come back after you log out'
    if (-not (Test-DaemonRuns)) {
        if (Test-Path $Launcher) { Start-Process -FilePath $Launcher } else { Start-Process -FilePath $Exe -ArgumentList 'daemon' -WindowStyle Hidden }
    }
}

function Uninstall-Service {
    if (-not $OnWindows) { return }
    Stop-RunningDaemon
    if (Get-Service -Name $ServiceName -ErrorAction SilentlyContinue) {
        $removed = $false
        if (Test-Path $Launcher) {
            if (Test-IsElevated) {
                try {
                    $proc = Start-Process -FilePath $Launcher -ArgumentList @('--uninstall-service') -Wait -PassThru -ErrorAction Stop
                    $removed = ($proc.ExitCode -eq 0)
                } catch { $removed = $false }
            } else {
                try {
                    $proc = Start-Process -FilePath $Launcher -ArgumentList @('--uninstall-service') -Verb RunAs -Wait -PassThru -ErrorAction Stop
                    $removed = ($proc.ExitCode -eq 0)
                } catch { $removed = $false }
            }
        } elseif (Test-IsElevated) {
            $removed = ((Invoke-Quiet { sc.exe delete $ServiceName }) -eq 0)
        }
        if ($removed) { Log-Ok "removed the Windows Service $ServiceName" } else { Log-Warn "could not remove the Windows Service $ServiceName (run in an elevated terminal to delete it)" }
    }
    if (Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue) {
        Stop-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue
        Unregister-ScheduledTask -TaskName $TaskName -Confirm:$false
        Log-Ok "removed the Scheduled Task $TaskName"
    }
}

# ---------------------------------------------------------------------------
# Claude Code's agent setup (CON-162): the harness's rules and self-check hook
# ---------------------------------------------------------------------------
# A file of the user's that differs is kept beside it before it is replaced.
function Put-File($from, $to) {
    New-Item -ItemType Directory -Force -Path (Split-Path $to) | Out-Null
    if ((Test-Path $to) -and ((Get-FileHash $from).Hash -ne (Get-FileHash $to).Hash)) {
        Copy-Item $to "$to.before-multitool-$(Stamp)"
        Log-Info "backed up $to"
    }
    if (-not (Test-Path $to) -or (Get-FileHash $from).Hash -ne (Get-FileHash $to).Hash) { Copy-Item $from $to -Force }
    New-Item -ItemType Directory -Force -Path (Split-Path $Manifest) | Out-Null
    $listed = if (Test-Path $Manifest) { Get-Content $Manifest } else { @() }
    if ($listed -notcontains $to) { Add-Content -Path $Manifest -Value $to }
    Log-Ok $to
}

# Adds the hook's SessionStart entry to settings.json (migrating any legacy UserPromptSubmit entry),
# or takes it out: the rest is left as it is. Answers whether it changed the file.
function Set-SettingsHook([string]$action) {
    $path = Join-Path $ClaudeDir 'settings.json'
    if ($action -eq 'remove' -and -not (Test-Path $path)) { return $false }
    $settings = if (Test-Path $path) { Get-Content $path -Raw | ConvertFrom-Json } else { [pscustomobject]@{} }
    if (-not $settings.PSObject.Properties['hooks']) { $settings | Add-Member -NotePropertyName hooks -NotePropertyValue ([pscustomobject]@{}) }
    $changed = $false
    function Remove-FromEvent([string]$ev) {
        if (-not $settings.hooks.PSObject.Properties[$ev]) { return $false }
        $evChanged = $false
        $groups = @($settings.hooks.$ev)
        $keptGroups = @()
        foreach ($g in $groups) {
            $orig = @($g.hooks)
            $kept = @($orig | Where-Object { $_.command -ne $HookCommand })
            if ($kept.Count -ne $orig.Count) { $evChanged = $true }
            if ($kept.Count -gt 0) {
                $g.hooks = $kept
                $keptGroups += $g
            }
        }
        if ($keptGroups.Count -gt 0) {
            $settings.hooks | Add-Member -NotePropertyName $ev -NotePropertyValue $keptGroups -Force
        } else {
            $settings.hooks.PSObject.Properties.Remove($ev)
            $evChanged = $true
        }
        return $evChanged
    }
    if ($action -eq 'add') {
        if (Remove-FromEvent 'UserPromptSubmit') { $changed = $true }
        $groups = @()
        if ($settings.hooks.PSObject.Properties['SessionStart']) { $groups = @($settings.hooks.SessionStart) }
        $present = @($groups | ForEach-Object { $_.hooks } | Where-Object { $_.command -eq $HookCommand }).Count -gt 0
        if (-not $present) {
            $groups += [pscustomobject]@{ hooks = @([pscustomobject]@{ type = 'command'; command = $HookCommand }) }
            $settings.hooks | Add-Member -NotePropertyName SessionStart -NotePropertyValue $groups -Force
            $changed = $true
        }
    } elseif ($action -eq 'remove') {
        foreach ($ev in @('SessionStart', 'PostCompact', 'UserPromptSubmit')) {
            if (Remove-FromEvent $ev) { $changed = $true }
        }
    }
    if (-not $changed) { return $false }
    if (Test-Path $path) { Copy-Item $path "$path.before-multitool-$(Stamp)" }
    New-Item -ItemType Directory -Force -Path $ClaudeDir | Out-Null
    $tmp = "$path.tmp"
    [IO.File]::WriteAllText($tmp, ($settings | ConvertTo-Json -Depth 32) + "`n")
    Move-Item $tmp $path -Force
    return $true
}

# A legacy claudebase / claude-code-sdlc setup, found and, on the user's word, deleted (CON-198), as
# install.sh does: its hooks and rules, a CLAUDE.md that names it, its settings, MCP server, plugin
# and marketplace, ~/.claudebase, and its lines in the PowerShell profile.
function Find-Claudebase {
    $found = @()
    $hooks = Join-Path $ClaudeDir 'hooks'
    if (Test-Path $hooks) { $found += Get-ChildItem $hooks -File | Where-Object { $_.Name -match '^(claudebase-|sdlc-)' } | ForEach-Object { $_.FullName } }
    $rules = Join-Path $ClaudeDir 'rules'
    $own = 'knowledge-base.md', 'knowledge-base-tool.md', 'subagent-onboarding.md', 'session-changelog.md'
    $sdlc = 'scratchpad.md', 'error-recovery.md', 'git.md', 'tool-limitations.md'
    $marked = ($found.Count -gt 0) -or [bool]($own | Where-Object { Test-Path (Join-Path $rules $_) }) -or (Test-Path (Join-Path $UserHome '.claudebase'))
    foreach ($n in $own) { $p = Join-Path $rules $n; if ((Test-Path $p) -and (Select-String -Path $p -Pattern 'claudebase|claude-code-sdlc' -Quiet)) { $found += $p } }
    if ($marked) { foreach ($n in $sdlc) { $p = Join-Path $rules $n; if (Test-Path $p) { $found += $p } } }
    $md = Join-Path $ClaudeDir 'CLAUDE.md'
    if ((Test-Path $md) -and (Select-String -Path $md -Pattern 'claudebase|claude-code-sdlc' -Quiet)) { $found += $md }
    foreach ($d in (Join-Path $ClaudeDir 'plugins/claudebase'), (Join-Path $ClaudeDir 'plugins/marketplaces/claudebase-dev'), (Join-Path $UserHome '.claudebase')) { if (Test-Path $d) { $found += $d } }
    if (Test-Path $ClaudeDir) { $found += Get-ChildItem $ClaudeDir -Directory | Where-Object { $_.Name -like 'claudebase-backup-*' } | ForEach-Object { $_.FullName } }
    # The agents and commands of the claude-code-sdlc pipeline, and the on-demand agents it generated.
    $pipelineAgents = 'architect', 'ba-analyst', 'build-runner', 'changelog-writer', 'code-reviewer', 'consolidator', 'corporate-code-style-reviewer', 'doc-updater', 'e2e-runner', 'planner', 'prd-writer', 'qa-engineer', 'qa-planner', 'red-team', 'refactor-cleaner', 'reflection', 'release-engineer', 'resource-architect', 'role-planner', 'security-auditor', 'test-writer', 'verifier'
    $pipelineCommands = 'bootstrap-feature', 'consolidate', 'context-refresh', 'develop-feature', 'implement-slice', 'knowledge-ingest', 'merge-ready', 'qa-cycle', 'reflect', 'release', 'update-claudebase'
    $sdlc = 'claudebase|claude-code-sdlc|sdlc|scratchpad|role-planner'
    $agents = Join-Path $ClaudeDir 'agents'
    if (Test-Path $agents) {
        foreach ($f in Get-ChildItem $agents -File -Filter '*.md') {
            $ondemand = $f.Name -like 'ondemand-*' -and (Select-String -Path $f.FullName -Pattern 'scope: on-demand' -Quiet)
            if ($ondemand -or (($pipelineAgents -contains $f.BaseName) -and (Select-String -Path $f.FullName -Pattern $sdlc -Quiet))) { $found += $f.FullName }
        }
    }
    $commands = Join-Path $ClaudeDir 'commands'
    if (Test-Path $commands) {
        foreach ($f in Get-ChildItem $commands -File -Filter '*.md') {
            if (($pipelineCommands -contains $f.BaseName) -and (Select-String -Path $f.FullName -Pattern $sdlc -Quiet)) { $found += $f.FullName }
        }
    }
    $found
}

function Remove-Claudebase {
    $found = @(Find-Claudebase)
    $settings = Join-Path $ClaudeDir 'settings.json'
    $claudeJson = Join-Path $UserHome '.claude.json'
    $legacyJson = @()
    if ((Test-Path $settings) -and ((Get-Content $settings -Raw) -match 'claudebase-|sdlc-|claudebase-dev')) { $legacyJson += $settings }
    if ((Test-Path $claudeJson) -and ((Get-Content $claudeJson -Raw) -match '"claudebase"')) { $legacyJson += $claudeJson }
    $profileHas = $PROFILE -and (Test-Path $PROFILE) -and (Select-String -Path $PROFILE -Pattern 'claudebase' -Quiet)
    if ($found.Count -eq 0 -and $legacyJson.Count -eq 0 -and -not $profileHas) { return }
    Log-Warn "a legacy claudebase setup is here; its rules and hooks contradict the harness's:"
    $lines = @($found) + @($legacyJson | ForEach-Object { "its entries in $_" })
    if ($profileHas) { $lines += "its lines in $PROFILE" }
    $lines | ForEach-Object { Write-Host "         $_" }
    $go = $Yes
    if (-not $go) { $go = (Read-Host 'Delete it, all of it (no backup)? [y/N]') -match '^(y|yes)$' }
    if (-not $go) { Log-Warn "kept: its instructions will contradict the harness's until it is gone"; return }
    foreach ($p in $found) { Remove-Item $p -Recurse -Force }
    if ($legacyJson -contains $settings) {
        $s = Get-Content $settings -Raw | ConvertFrom-Json
        if ($s.hooks) {
            foreach ($ev in @($s.hooks.PSObject.Properties.Name)) {
                $groups = @($s.hooks.$ev | ForEach-Object { $_.hooks = @($_.hooks | Where-Object { (Split-Path -Leaf (($_.command -split ' ')[0])) -notmatch '^(claudebase-|sdlc-)' }); $_ } | Where-Object { $_.hooks.Count -gt 0 })
                if ($groups.Count -gt 0) { $s.hooks.$ev = $groups } else { $s.hooks.PSObject.Properties.Remove($ev) }
            }
        }
        if ($s.extraKnownMarketplaces) { $s.extraKnownMarketplaces.PSObject.Properties.Remove('claudebase-dev') }
        $s | ConvertTo-Json -Depth 32 | Set-Content $settings -Encoding UTF8
    }
    if ($legacyJson -contains $claudeJson) {
        $c = Get-Content $claudeJson -Raw | ConvertFrom-Json
        if ($c.mcpServers) { $c.mcpServers.PSObject.Properties.Remove('claudebase') }
        if ($c.projects) { foreach ($pr in $c.projects.PSObject.Properties) { if ($pr.Value.mcpServers) { $pr.Value.mcpServers.PSObject.Properties.Remove('claudebase') } } }
        $c | ConvertTo-Json -Depth 64 | Set-Content $claudeJson -Encoding UTF8
    }
    if ($profileHas) { (Get-Content $PROFILE | Where-Object { $_ -notmatch 'claudebase' }) | Set-Content $PROFILE }
    Log-Ok 'deleted the legacy claudebase setup'
}

function Install-AgentSetup($src) {
    Remove-Claudebase
    $assets = Join-Path $src 'assets/claude'
    if (-not (Test-Path $assets)) { Log-Warn "no assets/claude in the source: Claude Code's agent setup skipped"; return }
    Put-File (Join-Path $assets 'rules/project-journal.md') (Join-Path $ClaudeDir 'rules/project-journal.md')
    Put-File (Join-Path $assets 'rules/cognitive-self-check.md') (Join-Path $ClaudeDir 'rules/cognitive-self-check.md')
    Put-File (Join-Path $assets "hooks/$HookName") $HookPath
    if (Set-SettingsHook 'add') { Log-Ok "$ClaudeDir\settings.json: the self-check hook added" } else { Log-Ok "$ClaudeDir\settings.json: the self-check hook is there" }
}

function Uninstall-AgentSetup {
    if (Set-SettingsHook 'remove') { Log-Ok "took the self-check hook out of $ClaudeDir\settings.json" }
    if (-not (Test-Path $Manifest)) { return }
    foreach ($file in Get-Content $Manifest) {
        if ($file -and (Test-Path $file)) { Remove-Item $file -Force; Log-Ok "removed $file" }
    }
    Remove-Item $Manifest -Force
    Log-Info 'kept the backups beside them (*.before-multitool-*): restore one by renaming it'
}

if ($Uninstall) {
    Uninstall-Service
    Uninstall-AgentSetup
    if (Test-Path $Exe) { Remove-Item $Exe -Force; Log-Ok "removed $Exe" } else { Log-Info "nothing installed at $Exe" }
    if (Test-Path $Launcher) { Remove-Item $Launcher -Force; Log-Ok "removed $Launcher" }
    if ($OnWindows) { Remove-FromPath; Log-Ok 'removed it from your user PATH' }
    Log-Info 'kept your data, delete it yourself if you want it gone:'
    Log-Info "  $AppData (sessions, journals, speech models, the daemon)"
    Log-Info "  $UserHome\.harness (profiles: settings and sign-ins; may hold a bot token)"
    exit 0
}

# The prebuilt multitool of a GitHub Release (CON-195): its zip and checksum, checked, then the
# zip's own install.ps1 -Local -NoBuild with the switches given. Nothing is installed when a
# download or a check fails.
# Downloads a release bundle (journal#1667): its size and where it comes from are said first, and
# its progress shown, since GitHub can take minutes (journal#1666). With curl.exe (Windows 10 and
# later), under 1 KB/s for a minute is a stall: it is tried again from where it stopped, five
# times in all, and what came is kept under %LOCALAPPDATA%\harness-multitool\downloads until it
# is checked, so running the line again goes on from there. MULTITOOL_STALL_SECONDS sets the
# minute, for a test. Without curl.exe, Invoke-WebRequest with its own progress bar.
function Get-Bundle([string]$Url, [string]$Name, [string]$Dest, [string]$What, [scriptblock]$Say) {
    $base = if ($env:LOCALAPPDATA) { $env:LOCALAPPDATA } else { [IO.Path]::GetTempPath() }
    $cache = Join-Path $base 'harness-multitool\downloads'
    New-Item -ItemType Directory -Force -Path $cache | Out-Null
    $part = Join-Path $cache "$Name.part"
    $from = ([Uri]$Url).Authority
    $mb = { param($n) '{0:N1} MB' -f ($n / 1MB) }
    $curl = Get-Command curl.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $curl) {
        & $Say "downloading $What, from $from"
        $ProgressPreference = 'Continue'
        Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $Dest
        return
    }
    $tls = if ($Url -like 'https:*') { @('--proto', '=https', '--tlsv1.2') } else { @() }
    $size = $null
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try { $head = & $curl.Source @tls -sIL $Url 2>$null } catch { $head = @() } finally { $ErrorActionPreference = $previous }
    foreach ($line in $head) { if ($line -match '^content-length:\s*(\d+)') { $size = [long]$Matches[1] } }
    if ($size -and (Test-Path $part) -and (Get-Item $part).Length -gt $size) { Remove-Item $part -Force }
    & $Say ("downloading $What" + $(if ($size) { ", $(& $mb $size)" }) + ", from $from")
    if ((Test-Path $part) -and (Get-Item $part).Length -gt 0) { & $Say "going on from the $(& $mb (Get-Item $part).Length) downloaded before" }
    $stall = if ($env:MULTITOOL_STALL_SECONDS) { $env:MULTITOOL_STALL_SECONDS } else { '60' }
    $bar = if ([Console]::IsErrorRedirected) { '-sS' } else { '--progress-bar' }
    for ($try = 1; ; $try++) {
        $have = if (Test-Path $part) { (Get-Item $part).Length } else { 0 }
        if ($size -and $have -eq $size) { break }
        & $curl.Source @tls -fL $bar -C - --speed-limit 1024 --speed-time $stall -o $part $Url
        $rc = $LASTEXITCODE
        if ($rc -eq 0) { break }
        $have = if (Test-Path $part) { (Get-Item $part).Length } else { 0 }
        # 28: slower than the limit; 18, 56: the connection dropped. Anything else will not mend.
        if ($rc -notin 18, 28, 56) { throw "no download of $Name from $from (curl $rc)" }
        if ($try -ge 5) { throw ("the download from $from stalled at $(& $mb $have)" + $(if ($size) { " of $(& $mb $size)" }) + ': run the line again, it goes on from there') }
        & $Say "the download stalled at $(& $mb $have); trying again from there ($try of 4)"
    }
    Move-Item -Force $part $Dest
}

function Install-Release {
    $releases = if ($env:MULTITOOL_RELEASES_URL) { $env:MULTITOOL_RELEASES_URL } else { 'https://github.com/codefather-labs/harness-multitool/releases' }
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $arch = $env:PROCESSOR_ARCHITECTURE
    if ($arch -ne 'AMD64') { Log-Error "no prebuilt multitool for ${arch}: build it with -FromSource"; exit 1 }
    $target = 'x86_64-pc-windows-msvc'
    $v = $Version
    if (-not $v) {
        # The latest release, from where /releases/latest leads: no API, no rate limit.
        $request = [System.Net.HttpWebRequest]::Create("$releases/latest")
        $request.AllowAutoRedirect = $false
        $request.Method = 'HEAD'
        try { $response = $request.GetResponse() } catch [System.Net.WebException] { $response = $_.Exception.Response }
        $location = if ($response) { $response.Headers['Location'] } else { $null }
        if ($response) { $response.Close() }
        if (-not $location -or $location -notmatch '/tag/v(.+)$') { Log-Error "cannot find the latest release at $releases/latest"; exit 1 }
        $v = [Uri]::UnescapeDataString($Matches[1])
    }
    $v = $v.TrimStart('v')
    if ($v -notmatch '^[0-9A-Za-z.+_-]+$') { Log-Error "not a version: $v"; exit 1 }
    $name = "multitool-$v-$target.zip"
    $at = "$releases/download/v$($v.Replace('+', '%2B'))/$($name.Replace('+', '%2B'))"
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("multitool-install-" + [Guid]::NewGuid())
    New-Item -ItemType Directory -Force -Path $tmp | Out-Null
    try {
        $zip = Join-Path $tmp $name
        try {
            Get-Bundle -Url $at -Name $name -Dest $zip -What "multitool $v for $target" -Say { param($m) Log-Info $m }
            Invoke-WebRequest -UseBasicParsing -Uri "$at.sha256" -OutFile "$zip.sha256"
        } catch { Log-Error "no download of $name at ${at}: $_"; exit 1 }
        $want = ((Get-Content "$zip.sha256" -Raw).Trim() -split '\s+')[0]
        $have = (Get-FileHash $zip -Algorithm SHA256).Hash
        if (-not $want -or $want -ne $have.ToLower() -and $want -ne $have) { Log-Error "the checksum of $name does not match: nothing installed"; exit 1 }
        Log-Ok 'checksum ok'
        $bundle = Join-Path $tmp 'bundle'
        Expand-Archive -Path $zip -DestinationPath $bundle
        $script = Join-Path $bundle 'install.ps1'
        if (-not (Test-Path $script) -or -not (Test-Path (Join-Path $bundle 'target\release\multitool.exe'))) { Log-Error 'the download is not a multitool bundle: nothing installed'; exit 1 }
        if ($NoClaudeCode) { Log-Warn '-NoClaudeCode only changes a build: the release has Claude Code in it (use -FromSource)' }
        $pass = @{ Local = $true; NoBuild = $true; Yes = $Yes; NoService = $NoService; NoAgentSetup = $NoAgentSetup }
        # Clean Windows 11 defaults to Get-ExecutionPolicy = Restricted, which blocks loading the
        # unpacked bundle\install.ps1 from disk even when the bootstrap ran via `irm ... | iex` (journal#2410).
        try { Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass -Force -ErrorAction SilentlyContinue } catch { }
        & $script @pass
        $code = $LASTEXITCODE
    } finally {
        Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }
    exit $code
}

if (-not $Local -and -not $FromSource -and $env:MULTITOOL_INSTALL_AGENT_ONLY -ne '1') {
    Install-Release
}

# The agent setup alone, for checking it off Windows (journal#1209): nothing is built or installed.
if ($env:MULTITOOL_INSTALL_AGENT_ONLY -eq '1') {
    Install-AgentSetup $PSScriptRoot
    exit 0
}

if ($NoBuild -and -not ($Local -and (Test-Path (Join-Path $PSScriptRoot 'target\release\multitool.exe')))) {
    Log-Error '-NoBuild needs -Local and a build in target\release\multitool.exe beside this script'
    exit 1
}
if (-not $NoBuild -and -not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Log-Error 'no Rust toolchain: install it from https://rustup.rs and run this again'
    exit 1
}
$missing = @()
if (-not $NoBuild -and -not (Get-Command git -ErrorAction SilentlyContinue)) { $missing += 'git' }
if ($missing.Count -gt 0) {
    Log-Warn ('needed to build, and missing: ' + ($missing -join ', '))
    $ids = @{ git = 'Git.Git' }
    $commands = $missing | ForEach-Object { "winget install --id $($ids[$_]) -e" }
    Log-Info ('this would run: ' + ($commands -join '; '))
    $go = $Yes
    if (-not $go) { $go = (Read-Host 'Run it? [y/N]') -match '^(y|yes)$' }
    if (-not $go) {
        Log-Error 'not installed. Install them yourself and run this again'
        exit 1
    }
    foreach ($command in $commands) { Invoke-Expression $command }
}

$clone = $null
if ($Local) {
    $src = $PSScriptRoot
    if (-not (Test-Path (Join-Path $src 'Cargo.toml'))) { Log-Error '-Local: no Cargo.toml beside this script'; exit 1 }
} else {
    $clone = Join-Path ([IO.Path]::GetTempPath()) ("harness-multitool-" + [Guid]::NewGuid())
    Log-Info "cloning $RepoUrl"
    git clone --depth 1 -q $RepoUrl $clone
    $src = $clone
}

$status = 0
try {
    # Claude Code as an adapter is in the default build (ADR 0020); -NoClaudeCode leaves it out.
    if ($NoBuild) {
        Log-Info 'installing the build beside this script (-NoBuild)'
    } else {
        $cargoArgs = @('build', '--release', '-p', 'multitool', '-p', 'multitool-daemon')
        if ($NoClaudeCode) { $cargoArgs += '--no-default-features' }
        Log-Info ('building: cargo ' + ($cargoArgs -join ' '))
        Push-Location $src
        try {
            & cargo @cargoArgs
            if ($LASTEXITCODE -ne 0) { Log-Error 'the build failed'; exit 1 }
        } finally { Pop-Location }
    }

    New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
    # A running daemon keeps its file open: it stops first, and the task starts the new one.
    if (-not $NoService) { Stop-RunningDaemon }
    function Install-Binary([string]$Source, [string]$Dest) {
        if (-not (Test-Path $Source)) { return }
        if (Test-Path $Dest) {
            try {
                Copy-Item $Source $Dest -Force -ErrorAction Stop
                return
            } catch {
                # Windows locks running .exe files (e.g. chrome-host, open TUI windows, or a
                # service running without elevation), but NTFS allows renaming a running .exe.
                $old = "$Dest.old." + [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
                Move-Item $Dest $old -Force
            }
        }
        Copy-Item $Source $Dest -Force
    }
    Install-Binary (Join-Path $src 'target\release\multitool.exe') $Exe
    Log-Ok "installed $Exe"
    $builtLauncher = Join-Path $src 'target\release\multitool-daemon.exe'
    if (Test-Path $builtLauncher) { Install-Binary $builtLauncher $Launcher; Log-Ok "installed $Launcher" }
    Get-ChildItem $BinDir -Filter '*.old.*' -ErrorAction SilentlyContinue | ForEach-Object { Remove-Item $_.FullName -Force -ErrorAction SilentlyContinue }

    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (($path -split ';') -notcontains $BinDir) {
        [Environment]::SetEnvironmentVariable('Path', (($path, $BinDir | Where-Object { $_ }) -join ';'), 'User')
        Log-Ok "added $BinDir to your user PATH: open a new terminal to use it"
    }
    # Another multitool found first on PATH would be the one a new terminal runs.
    $first = Get-Command multitool -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($first -and $first.Source -ne $Exe) {
        Log-Warn "another multitool comes first on your PATH: $($first.Source). Remove it, or run $Exe"
    }
    $version = & $Exe --version
    if ($LASTEXITCODE -ne 0) { Log-Error 'the installed binary does not run'; exit 1 }
    Log-Ok "it runs: $version"

    if ($NoService) { Start-InBackground } else { try { Install-Service } catch { Log-Error "the service was not registered: $_"; $status = 1; Start-InBackground } }
    if (-not $NoAgentSetup) { Install-AgentSetup $src }

    # What works, before saying it does (CON-162).
    Write-Host ''
    Log-Info 'checking the install'
    function Check($what, [scriptblock]$test) {
        $ok = $false
        try { $ok = [bool](& $test) } catch { $ok = $false }
        if ($ok) { Log-Ok $what } else { Log-Error "${what}: no"; $script:status = 1 }
    }
    Check 'multitool runs' { (Invoke-Quiet { & $Exe --version }) -eq 0 }
    $answered = $false
    foreach ($i in 1..30) { if (Test-DaemonRuns) { $answered = $true; break }; Start-Sleep -Milliseconds 500 }
    Check 'the daemon answers' { $answered }
    if (-not $NoService -and $OnWindows) {
        if ($script:InstalledKind -eq 'task') {
            Check "the task $TaskName is registered" { [bool](Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue) }
        } else {
            Check "the Windows Service $ServiceName is running" { (Get-Service -Name $ServiceName -ErrorAction SilentlyContinue).Status -eq 'Running' }
        }
    }
    if (-not $NoAgentSetup -and (Test-Path (Join-Path $src 'assets/claude'))) {
        Check "the rules are in $ClaudeDir\rules" { (Test-Path (Join-Path $ClaudeDir 'rules/project-journal.md')) -and (Test-Path (Join-Path $ClaudeDir 'rules/cognitive-self-check.md')) }
        Check 'the self-check hook runs' { (powershell -NoProfile -ExecutionPolicy Bypass -File $HookPath | ConvertFrom-Json).hookSpecificOutput.hookEventName -eq 'UserPromptSubmit' }
        Check 'settings.json calls it' { (Get-Content (Join-Path $ClaudeDir 'settings.json') -Raw).Contains($HookPath.Replace('\', '\\')) }
    }
} finally {
    if ($clone) { Remove-Item $clone -Recurse -Force -ErrorAction SilentlyContinue }
}

Write-Host ''
if ($status -eq 0) { Write-Host 'harness-multitool installed.' -ForegroundColor White } else { Write-Host 'harness-multitool installed, with the problems above.' -ForegroundColor White }
Write-Host ''
Write-Host '  multitool                  open it; s opens the settings'
Write-Host '  Settings, Provider         choose an adapter and sign in'
Write-Host '  Settings, Telegram         a bot token, to reach your sessions from a chat'
Write-Host '  Settings, Speech to text   choose and download an engine'
Write-Host '  .\install.ps1 -Uninstall   remove it, keeping your data'
Write-Host ''
exit $status
