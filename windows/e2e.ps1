# Disposable, elevated Windows runner only. This installs actual network drivers.
param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = 'Stop'
$Setup = (Resolve-Path $Setup).Path
$bin = "$env:ProgramFiles\Sideroute"
$app = "$bin\Sideroute.exe"
$data = "$env:ProgramData\Sideroute"
$pf = "$env:ProgramFiles\ProxiFyre"
$direct = "$env:SystemRoot\System32\curl.exe"
$selected = "$env:TEMP\SrPicked.exe"
if ((Test-Path $bin) -or (Test-Path $data) -or (Test-Path $pf)) { throw 'Expected a clean machine' }
Copy-Item $direct $selected
function Invoke-App($file, $arguments) {
    Write-Host "Running $(Split-Path -Leaf $file) $($arguments.Split(' ')[0])"
    $watch = $arguments -match '^(setup|uninstall)\b'
    if ($watch) {
        Register-CimIndicationEvent -ClassName Win32_ProcessStartTrace -SourceIdentifier SrStarts | Out-Null
    }
    try {
        $p = Start-Process $file -ArgumentList $arguments -PassThru -RedirectStandardError "$env:TEMP\sr-error.txt"
        # Windows PowerShell needs the handle open to retain ExitCode after exit.
        $null = $p.Handle
        if (!$p.WaitForExit(180000)) { throw 'Process did not exit' }
        if ($watch) {
            # A later process event confirms that the subscription is live and
            # lets WMI deliver events for short-lived children before we read them.
            $marker = Start-Process "$env:SystemRoot\System32\where.exe" -ArgumentList '/q where.exe' -PassThru -Wait
            Wait-Until 'process trace' {
                $events = @(Get-Event -SourceIdentifier SrStarts -ErrorAction SilentlyContinue |
                    ForEach-Object { $_.SourceEventArgs.NewEvent })
                $events.ProcessID -contains $marker.Id
            }
            $events = @(Get-Event -SourceIdentifier SrStarts | ForEach-Object { $_.SourceEventArgs.NewEvent })
            if ($events.ProcessID -notcontains $p.Id) { throw 'Setup missing from process trace' }
            $children = @($events | Where-Object ParentProcessID -eq $p.Id | ForEach-Object ProcessName)
            Write-Host "Direct children [$($children -join ', ')]"
            if ($children -match '^(powershell|cmd|curl|schtasks)\.exe$') { throw 'Unexpected setup helper' }
        }
    } finally {
        if ($watch) {
            Unregister-Event -SourceIdentifier SrStarts
            Remove-Event -SourceIdentifier SrStarts -ErrorAction SilentlyContinue
        }
    }
    if ($p.ExitCode -ne 0) {
        Get-Content "$env:TEMP\sr-error.txt" | ForEach-Object { $_ -replace '\b(\d+\.){3}\d+','[address]' }
        throw "Process failed ($($p.ExitCode))" }
}
function Wait-Until($label, [scriptblock]$condition) {
    for ($i = 0; $i -lt 60; $i++) {
        if (& $condition) { Write-Host "$label OK"; return }
        Start-Sleep 1
    }
    throw "Timed out waiting for $label"
}
function Assert-Trace($file, $expected) {
    $trace = & $file -q -4 --noproxy '*' -fsS --max-time 15 https://www.cloudflare.com/cdn-cgi/trace
    if ($expected -eq 'blocked') {
        if ($LASTEXITCODE -eq 0 -or $trace) { throw "Selected request succeeded while blocked ($($trace -match '^warp='), curl $LASTEXITCODE)" }
    } elseif ($LASTEXITCODE -ne 0 -or $trace -notcontains "warp=$expected") {
        throw "Expected warp=$expected, got $($trace -match '^warp=') (curl $LASTEXITCODE)"
    }
    Write-Host "$(Split-Path -Leaf $file) $expected OK"
}
function Test-FilterReady {
    # RUNNING precedes the monitor closing the old TCP connections. Wait
    # for that transaction to finish or it can reset our new probe too.
    if ((Get-Service ProxiFyreService).Status -ne 'Running') { return $false }
    try {
        $lock = [IO.File]::Open("$data\state.lock", 'Open', 'Read', 'None')
        $lock.Dispose()
        return $true
    } catch [IO.IOException] {
        return $false
    }
}

# Keep the selected name alive through a real monitor tick, without changing
# which running programs match. Learning the image must not replace the service.
function Assert-LearnImage {
    $before = (Get-Process ProxiFyre).Id
    Copy-Item "$env:SystemRoot\System32\ping.exe" $selected -Force
    $p = Start-Process $selected -ArgumentList '-n 90 127.0.0.1' -WindowStyle Hidden -PassThru
    try {
        Wait-Until 'monitor learned selected path' {
            $routes = Get-Content -Raw "$data\routes.json" | ConvertFrom-Json
            ($routes.images.'SrPicked.exe' -eq $selected -or $routes.apps -contains $selected) -and (Test-FilterReady)
        }
        if ((Get-Process ProxiFyre).Id -ne $before) { throw 'Learning the image restarted the filter' }
    } finally {
        $p.Kill()
        $p.WaitForExit()
        Copy-Item $direct $selected -Force
    }
}

# Stretch the real monitor's stop/start interval. Suspend only our disposable
# tray as soon as SCM reports StopPending or Stopped. The service runs in
# another process and can finish stopping while the tray is suspended.
function Assert-Restart {
    if (!('SrPause' -as [type])) {
        Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
public static class SrPause {
    [DllImport("ntdll.dll")] public static extern int NtSuspendProcess(System.IntPtr process);
    [DllImport("ntdll.dll")] public static extern int NtResumeProcess(System.IntPtr process);
}
'@
    }
    $tray = Get-Process Sideroute
    $service = Get-Service ProxiFyreService
    $parentPath = "$env:TEMP\SrLaunch.exe"
    $helpers = @()
    $parents = @()
    Copy-Item "$env:SystemRoot\System32\cmd.exe" $parentPath
    $loop = $null
    $stop = "$env:TEMP\SrStop"
    Remove-Item $stop -ErrorAction SilentlyContinue
    try {
        Invoke-App $app "toggle `"$parentPath`""
        $config = Get-Content -Raw "$pf\app-config.json" | ConvertFrom-Json
        if ($config.proxies[0].appNames -notcontains $selected) { throw 'Expected an exact path for the selected probe' }
        Assert-Trace $selected on
        $loop = Start-Job -ArgumentList $selected,$stop -ScriptBlock {
            param($file, $stop)
            while (!(Test-Path $stop)) {
                $trace = & $file -q -4 --noproxy '*' -fs --max-time 10 https://www.cloudflare.com/cdn-cgi/trace
                if ($trace -contains 'warp=off') { throw 'Direct connection during filter change' }
                if ($trace -contains 'warp=on') { 'on' }
            }
        }
        Wait-Until 'selected loop active' { (Receive-Job $loop -Keep) -contains 'on' }
        # Keep the leak probe running across attempts. Only a missed SCM
        # transition is retryable. Each new helper forces a new configuration.
        for ($attempt = 1; $attempt -le 4; $attempt++) {
            $child = "SrChild$attempt.exe"
            $childPath = Join-Path $env:TEMP $child
            Copy-Item "$env:SystemRoot\System32\ping.exe" $childPath
            $helpers += $childPath
            $before = (Get-Process ProxiFyre).Id
            $parent = Start-Process $parentPath -ArgumentList "/d /c $child -n 90 127.0.0.1" -WorkingDirectory $env:TEMP -WindowStyle Hidden -PassThru
            $parents += $parent
            $caught = $false
            $timer = [Diagnostics.Stopwatch]::StartNew()
            do {
                $service.Refresh()
                if ($service.Status -in 'StopPending','Stopped') {
                    if ([SrPause]::NtSuspendProcess($tray.Handle)) { throw 'Cannot pause monitor' }
                    try {
                        $service.Refresh()
                        if ($service.Status -eq 'StopPending') {
                            $service.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(15))
                        }
                        if ($service.Status -eq 'Stopped') {
                            $caught = $true
                            Assert-Trace $direct off
                            1..3 | ForEach-Object { Assert-Trace $selected blocked }
                        }
                    } finally {
                        if ([SrPause]::NtResumeProcess($tray.Handle)) { throw 'Cannot resume monitor' }
                    }
                    break
                }
                if ($timer.Elapsed.TotalSeconds -gt 20) { break }
            } while ($true)
            Wait-Until 'helper restart' {
                (Test-FilterReady) -and (Get-Process ProxiFyre).Id -ne $before -and
                (Select-String -SimpleMatch -Quiet $child "$pf\app-config.json")
            }
            if ($caught) { break }
            Write-Host "Missed restart window on attempt $attempt"
        }
        if (!$caught) { throw 'Missed every restart window' }
        Assert-Trace $selected on
    } finally {
        if ($loop) {
            New-Item -ItemType File $stop | Out-Null
            $loop | Wait-Job | Out-Null
        }
        foreach ($path in $helpers) {
            Get-Process SrChild* -ErrorAction SilentlyContinue | Where-Object Path -eq $path | Stop-Process
        }
        foreach ($launcher in $parents) {
            if (!$launcher.WaitForExit(5000)) { throw 'Helper did not exit' }
        }
        foreach ($path in $helpers) { [IO.File]::Delete($path) }
        Invoke-App $app "toggle `"$parentPath`""
        Remove-Item $parentPath
        if ($loop) {
            Remove-Item $stop
            Receive-Job $loop -Wait -AutoRemoveJob -ErrorAction Stop | Out-Null
        }
    }
}

# Start the child after the rule is active. A second program with the same
# helper name makes an HTTPS request so this checks the actual filter, too.
function Assert-LateHelper {
    $dir = Join-Path $env:TEMP 'Sideroute helper test'
    $probe = Join-Path $env:TEMP 'SrHelper.exe'
    New-Item -ItemType Directory $dir | Out-Null
    Copy-Item "$env:SystemRoot\System32\cmd.exe" "$dir\SrParent.exe"
    Copy-Item "$env:SystemRoot\System32\ping.exe" "$dir\SrHelper.exe"
    Copy-Item $direct $probe
    try {
        Invoke-App $app 'toggle SrParent.exe'
        Assert-Trace $probe off
        $parent = Start-Process "$dir\SrParent.exe" -WorkingDirectory $dir -ArgumentList '/d /c SrHelper.exe -n 90 127.0.0.1' -PassThru
        Wait-Until 'new helper discovered' {
            (Get-Content -Raw "$data\routes.json" | ConvertFrom-Json).related."$dir\SrParent.exe" -contains "$dir\SrHelper.exe"
        }
        Wait-Until 'filter applied' {
            (Test-FilterReady) -and
            (Select-String -SimpleMatch -Quiet 'srhelper.exe' "$pf\app-config.json")
        }
        # Same basename in another directory must stay direct. Replace the
        # helper with our HTTPS probe at the exact remembered path.
        Assert-Trace $probe off
        Get-Process SrHelper | Where-Object Path -eq "$dir\SrHelper.exe" | Stop-Process
        if (!$parent.WaitForExit(5000)) { throw 'Helper did not stop' }
        Copy-Item $direct "$dir\SrHelper.exe" -Force
        Assert-Trace "$dir\SrHelper.exe" on
        Assert-Trace $selected on
        Invoke-App $app 'toggle SrParent.exe'
        Assert-Trace $probe off
    } finally {
        Get-Process SrHelper -ErrorAction SilentlyContinue | Where-Object Path -eq "$dir\SrHelper.exe" | Stop-Process
        if ($parent) { $null = $parent.WaitForExit(5000) }
        Remove-Item -Recurse -Force $dir
        Remove-Item $probe
    }
}

# A different image at the same path tests the first packet of each protocol.
# Never print the STUN response, which contains the public address.
function Assert-AppUpdate {
    $root = "$env:ProgramFiles\SrFixture"
    $outside = "$env:ProgramFiles\SrFixtureBeta"
    $probe = "$env:TEMP\sr-udp.exe"
    rustc --edition 2024 "$PSScriptRoot\udp-probe.rs" -o $probe
    if ($LASTEXITCODE) { throw 'UDP probe build failed' }
    $peer = ([Net.Dns]::GetHostAddresses('stun.cloudflare.com') |
        Where-Object AddressFamily -eq InterNetwork | Select-Object -First 1).IPAddressToString + ':3478'
    $baseline = & $probe $peer
    if ($LASTEXITCODE -or !$baseline) { throw 'No direct STUN response' }
    function Test-Image($path, $mode) {
        Copy-Item $probe $path -Force
        $mapped = & $path $peer
        if ($LASTEXITCODE -or !$mapped -or (($mapped -ne $baseline) -ne ($mode -eq 'on'))) {
            throw "Unexpected UDP route for $(Split-Path -Leaf $path)"
        }
        Write-Host "$(Split-Path -Leaf $path) first UDP $mode OK"
        Copy-Item $direct $path -Force
        Assert-Trace $path $mode
    }
    New-Item -ItemType Directory "$root\app-1.0",$outside | Out-Null
    try {
        $main = "$root\app-1.0\Main.exe"
        Copy-Item $direct $main
        Invoke-App $app "toggle `"$main`""
        $service = (Get-CimInstance Win32_Service -Filter "Name='ProxiFyreService'").ProcessId
        Test-Image $main on
        Test-Image "$root\app-1.0\Voice.exe" on
        New-Item -ItemType Directory "$root\app-1.1" | Out-Null
        Remove-Item "$root\app-1.0" -Recurse -Force
        $next = "$root\app-1.1\Renamed.exe"
        Test-Image $next on
        Test-Image "$root\app-1.1\Video.exe" on
        Test-Image "$outside\Renamed.exe" off
        if ((Get-CimInstance Win32_Service -Filter "Name='ProxiFyreService'").ProcessId -ne $service) { throw 'Unexpected filter restart' }
        Invoke-App $app "toggle `"$next`""
        Test-Image "$root\app-1.1\Video.exe" off
        Assert-Trace $selected on
    } finally {
        Remove-Item $root,$outside,$probe -Recurse -Force
    }
}

# Exercise only the documentation address used by the tray's route lookup.
# Never take the runner's default route or its control connection offline.
function Assert-NetworkChange {
    $log = "$data\Sideroute.log"
    function Count-Log($pattern) {
        @(Select-String -SimpleMatch -Path $log -Pattern $pattern).Count
    }
    $prefix = '192.0.2.1/32'
    $fallback = '192.0.2.0/24'
    if (Get-NetRoute -DestinationPrefix $prefix,$fallback -ErrorAction SilentlyContinue) {
        throw 'Route probe prefixes already in use'
    }
    $upstream = (Find-NetRoute -RemoteIPAddress '192.0.2.1' | Where-Object DestinationPrefix).InterfaceIndex
    $tunnel = (Get-NetAdapter -Name Sideroute).ifIndex
    $loopback = (Get-NetIPAddress -IPAddress '127.0.0.1').InterfaceIndex
    $route = @{ DestinationPrefix = $prefix; InterfaceIndex = $upstream; PolicyStore = 'ActiveStore' }
    $starts = Count-Log 'tunnel: starting'
    $lost = Count-Log 'network: unavailable'
    $returned = Count-Log 'network: returned'
    $primary = $backup = $other = $null
    try {
        # Removing the specific route leaves only the tunnel for the probe,
        # just as when a physical adapter temporarily loses its default route.
        $primary = New-NetRoute @route
        $backup = New-NetRoute -DestinationPrefix $fallback -InterfaceIndex $tunnel -PolicyStore ActiveStore
        $primary | Remove-NetRoute -Confirm:$false
        $primary = $null
        Wait-Until 'upstream route loss observed' {
            if ((Count-Log 'tunnel: starting') -ne $starts) { throw 'Tunnel rebuilt during route loss' }
            (Count-Log 'network: unavailable') -gt $lost
        }
        $primary = New-NetRoute @route
        Wait-Until 'same upstream restored' {
            if ((Count-Log 'tunnel: starting') -ne $starts) { throw 'Tunnel rebuilt on same route' }
            (Count-Log 'network: returned') -gt $returned
        }
        Assert-Trace $selected on
        if ((Count-Log 'tunnel: starting') -ne $starts) { throw 'Tunnel rebuilt on same route' }
        $backup | Remove-NetRoute -Confirm:$false
        $backup = $null
        $primary | Remove-NetRoute -Confirm:$false
        $primary = $null
        # A different interface for the probe must trigger a real reconnect.
        $ok = Count-Log 'handshake ok'
        $changes = Count-Log 'connect reason: network change'
        $other = New-NetRoute -DestinationPrefix $prefix -InterfaceIndex $loopback -PolicyStore ActiveStore
        Wait-Until 'changed upstream reconnected' {
            (Count-Log 'connect reason: network change') -gt $changes -and (Count-Log 'handshake ok') -gt $ok
        }
        $other | Remove-NetRoute -Confirm:$false
        $other = $null
        Wait-Until 'original interface reconnected' {
            (Count-Log 'connect reason: network change') -ge ($changes + 2) -and (Count-Log 'handshake ok') -ge ($ok + 2)
        }
        Assert-Trace $selected on
        Assert-Trace $direct off
    } finally {
        foreach ($entry in $backup,$primary,$other) {
            if ($entry) { $entry | Remove-NetRoute -Confirm:$false -ErrorAction SilentlyContinue }
        }
    }
}

function Assert-Ready {
    Wait-Until 'WireGuard handshake' {
        (Test-Path "$data\Sideroute.log") -and (Select-String -Quiet 'handshake ok' "$data\Sideroute.log")
    }
    if ((Get-FileHash $app).Hash -ne (Get-FileHash $Setup).Hash) { throw 'Installed binary differs' }
    if ((Get-FileHash "$bin\wireguard.dll").Hash -ne (Get-FileHash target/payload/wireguard.dll).Hash) { throw 'WireGuard payload differs' }
}
try {
    Assert-Trace $direct off
    Invoke-App $Setup 'setup --quiet --warp'
    Assert-Ready
    if ((Get-Content -Raw "$data\shortcut.txt") -ne 'Ctrl+Shift+F10') { throw 'Quiet setup shortcut' }
    if (Test-Path "$env:PUBLIC\Desktop\ProxiFyre.lnk") { throw 'Unexpected ProxiFyre shortcut' }
    $rule = Get-NetFirewallRule -DisplayName 'Sideroute (UDP)'
    if (@($rule).Count -ne 1 -or ($rule | Get-NetFirewallApplicationFilter).Program -ne $app -or
        ($rule | Get-NetFirewallPortFilter).Protocol -ne 'UDP' -or $rule.Action -ne 'Block' -or $rule.Direction -ne 'Inbound') { throw 'Unexpected firewall action' }
    $probe = & $direct -q -4 --socks5 127.0.0.1:40871 -fsS --max-time 20 https://www.cloudflare.com/cdn-cgi/trace
    if ($LASTEXITCODE -or $probe -notcontains 'warp=on') { throw 'SOCKS tunnel failed' }
    Write-Host 'SOCKS tunnel OK'
    Invoke-App $app 'tray'
    if (@(Get-Process Sideroute).Count -ne 1) { throw 'Multiple tray instances' }
    $registration = (Get-Content -Raw "$data\client.json" | ConvertFrom-Json).warp.id
    if (!$registration) { throw 'No WARP registration' }
    Invoke-App $app 'toggle SrPicked.exe'
    Assert-Trace $selected on
    Assert-Trace $direct off
    Invoke-App $app 'toggle SrPicked.exe'
    Assert-Trace $selected off
    if ((Test-Path "$pf\app-config.json") -and (Select-String -SimpleMatch -Quiet '127.0.0.1:40871' "$pf\app-config.json")) {
        throw 'Stale redirect after deselection'
    }
    # Exercise backup/restore in the same registration as the clean-install path.
    Set-Content -Path "$pf\app-config.json" -Value '{"proxies":[{"appNames":["unused.exe"],"socks5ProxyEndpoint":"127.0.0.1:40871"}]}'
    $previous = (Get-FileHash "$pf\app-config.json").Hash
    Invoke-App $app 'toggle SrPicked.exe'
    Assert-Trace $selected on
    Assert-NetworkChange
    Assert-LearnImage
    Assert-Restart
    Assert-LateHelper
    Assert-AppUpdate
    # Stop-Service waits for a stable Stopped state and can report a failure
    # when the monitor already restarted it. Check SCM's response to the stop
    # request and require a *new* successful apply before probing the result.
    $log = "$data\Sideroute.log"
    $before = @(Select-String -SimpleMatch 'ProxiFyre: redirecting' $log).Count
    sc.exe stop ProxiFyreService
    if ($LASTEXITCODE) { throw "SCM rejected the stop request ($LASTEXITCODE)" }
    Wait-Until 'redirector recovery' {
        (Test-FilterReady) -and @(Select-String -SimpleMatch 'ProxiFyre: redirecting' $log).Count -gt $before
    }
    Assert-Trace $selected on
    Assert-Trace $direct off
    # A partial write must not silently reset the rule or turn the app direct.
    $saved = [IO.File]::ReadAllBytes("$data\routes.json")
    try {
        [IO.File]::WriteAllText("$data\routes.json", '{')
        if ([IO.File]::ReadAllText("$data\routes.json") -ne '{') { throw 'Failed to inject corruption' }
        $bad = Start-Process $app -ArgumentList 'toggle other.exe' -PassThru
        if (!$bad.WaitForExit(20000) -or $bad.ExitCode -eq 0) { throw 'Accepted a corrupt program list' }
        Assert-Trace $selected on
    } finally {
        [IO.File]::WriteAllBytes("$data\routes.json", $saved)
    }
    Stop-ScheduledTask Sideroute
    Wait-Until 'tray exit' { !(Get-Process Sideroute -ErrorAction SilentlyContinue) }
    Assert-Trace $selected blocked
    $stun = 'stun.cloudflare.com:3478'
    $probe = "$env:TEMP\sr-down.exe"
    rustc --edition 2024 "$PSScriptRoot\udp-probe.rs" -o $probe
    if ($LASTEXITCODE) { throw 'UDP probe build failed' }
    Copy-Item $probe $selected -Force
    $leak = & $selected $stun 2>$null
    if (!$LASTEXITCODE -or $leak) { throw 'UDP worked with tunnel down' }
    $control = & $probe $stun
    if ($LASTEXITCODE -or !$control) { throw 'Direct UDP control failed' }
    Write-Host 'UDP blocked with tray down, direct control OK'
    Copy-Item $direct $selected -Force
    Remove-Item $probe
    Assert-Trace $direct off
    Clear-Content "$data\Sideroute.log"
    Start-ScheduledTask Sideroute
    Assert-Ready
    Assert-Trace $selected on
    Clear-Content "$data\Sideroute.log"
    # v0.1.0 inherited this attribute when run from read-only installation media.
    (Get-Item $app).IsReadOnly = $true
    [IO.File]::WriteAllText("$data\shortcut.txt", 'Ctrl+Shift+K')
    Invoke-App $Setup 'setup --quiet'
    Assert-Ready
    if ((Get-Content -Raw "$data\shortcut.txt") -ne 'Ctrl+Shift+K') { throw 'Shortcut changed during upgrade' }
    if ((Get-Content -Raw "$data\client.json" | ConvertFrom-Json).warp.id -ne $registration) { throw 'Registration changed' }
    Assert-Trace $selected on
    Assert-Trace $direct off
} catch {
    Get-NetAdapter | Format-Table InterfaceDescription, Status
    Get-NetAdapterBinding | Where-Object DisplayName -match 'Filter|NT Kernel' | Format-Table DisplayName, Enabled
    Get-ChildItem "$pf\logs" -File -ErrorAction SilentlyContinue | ForEach-Object {
        Get-Content $_ -Tail 15 | Where-Object { $_ -match 'associated|running|failed|error' } |
            ForEach-Object { $_ -replace '\b(\d+\.){3}\d+','[address]' }
    }
    Get-Service ProxiFyreService -ErrorAction SilentlyContinue | Format-Table Status, Name
    Get-ScheduledTaskInfo Sideroute -ErrorAction SilentlyContinue | Format-Table LastTaskResult
    Get-Content "$data\Sideroute.log" -ErrorAction SilentlyContinue -Tail 20 |
        ForEach-Object { $_ -replace '\b(\d+\.){3}\d+','[address]' }
    throw
} finally {
    if (Test-Path $data) { Invoke-App $Setup 'uninstall --quiet --purge' }
    Remove-Item $selected
}
Wait-Until 'uninstall' {
    !(Get-NetFirewallRule -DisplayName 'Sideroute (UDP)' -ErrorAction SilentlyContinue) -and
    !(Test-Path $bin) -and !(Test-Path $data) -and
    !(Test-Path "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\Sideroute.lnk") -and
    !(Test-Path 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Sideroute') -and
    !(Get-ScheduledTask Sideroute -ErrorAction SilentlyContinue) -and
    !(Get-NetAdapter -Name Sideroute -ErrorAction SilentlyContinue) -and
    !(Get-Process Sideroute -ErrorAction SilentlyContinue) -and
    (Get-Service ProxiFyreService).Status -eq 'Stopped' -and
    !(Test-Path "$pf\app-config.json.before-Sideroute") -and
    (Test-Path "$pf\app-config.json") -and (Get-FileHash "$pf\app-config.json").Hash -eq $previous
}
Assert-Trace $direct off
