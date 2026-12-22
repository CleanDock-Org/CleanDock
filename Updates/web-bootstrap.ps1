# Source for the small Windows web-installer bootstrap. No elevation, no
# execution-policy changes, only a verified installer from the configured repo.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Net.Http
[System.Windows.Forms.Application]::EnableVisualStyles()
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Repo = 'DesktopUI-Team/DesktopUI'
$AllowedHosts = @('api.github.com','github.com','release-assets.githubusercontent.com','objects.githubusercontent.com')
$MaxInstaller = 150MB
$MaxMeta = 1MB
$script:Busy = $false
$script:Release = $null
$script:TokenSource = $null
$script:SetupProcess = $null
$script:SetupDirectory = $null
$script:SetupFileName = $null
$handler = New-Object Net.Http.HttpClientHandler
$handler.AllowAutoRedirect = $false
$client = [Net.Http.HttpClient]::new($handler)
$client.Timeout = [TimeSpan]::FromMinutes(4)
$client.DefaultRequestHeaders.UserAgent.ParseAdd('DesktopUI-WebInstaller/1.0')
$client.DefaultRequestHeaders.Accept.ParseAdd('application/vnd.github+json')

$form = New-Object Windows.Forms.Form
$form.Text = 'DesktopUI — Web installer'
$form.StartPosition = 'CenterScreen'
$form.ClientSize = [Drawing.Size]::new(510,340)
$form.MinimumSize = [Drawing.Size]::new(526,379)
$form.MaximizeBox = $false
$form.FormBorderStyle = 'FixedDialog'
$form.BackColor = [Drawing.Color]::FromArgb(24,27,33)
$form.ForeColor = [Drawing.Color]::FromArgb(235,239,246)
$form.Font = [Drawing.Font]::new('Segoe UI',10)
function New-Label([string]$text,[int]$x,[int]$y,[int]$w,[int]$h,[float]$size) {
    $l = New-Object Windows.Forms.Label
    $l.Text = $text
    $l.Location = [Drawing.Point]::new($x,$y)
    $l.Size = [Drawing.Size]::new($w,$h)
    $l.Font = [Drawing.Font]::new('Segoe UI',$size)
    $l.ForeColor = $form.ForeColor
    $form.Controls.Add($l)
    return $l
}
[void](New-Label 'DesktopUI' 24 18 460 43 26)
$subtitle = New-Label 'Online installer  ·  Windows 11' 26 68 450 25 11
$subtitle.ForeColor = [Drawing.Color]::FromArgb(166,183,207)
$versionLabel = New-Label 'Ready to check for a release' 26 113 460 32 16
$statusLabel = New-Label 'The latest stable installer will be verified before it opens.' 26 158 458 82 10
$progress = New-Object Windows.Forms.ProgressBar
$progress.Location = [Drawing.Point]::new(26,245)
$progress.Size = [Drawing.Size]::new(458,13)
$progress.Style = 'Continuous'
$progress.Maximum = 1000
$form.Controls.Add($progress)
function New-Button([string]$text,[int]$x,[int]$w,[bool]$primary) {
    $b = New-Object Windows.Forms.Button
    $b.Text = $text
    $b.Size = [Drawing.Size]::new($w,38)
    $b.Location = [Drawing.Point]::new($x,280)
    $b.FlatStyle = 'Flat'
    $b.FlatAppearance.BorderSize = 0
    if ($primary) { $b.BackColor = [Drawing.Color]::FromArgb(43,105,185) }
    else { $b.BackColor = [Drawing.Color]::FromArgb(49,55,65) }
    $b.ForeColor = $form.ForeColor
    $form.Controls.Add($b)
    return $b
}
$check = New-Button 'Check again' 26 135 $false
$download = New-Button 'Download & install' 171 190 $true
$close = New-Button 'Close' 371 113 $false
$download.Enabled = $false

function Wait-Task($task) {
    while (-not $task.IsCompleted) {
        [Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 35
    }
    if ($task.IsCanceled -or $script:TokenSource.IsCancellationRequested) {
        throw 'Download/check cancelled or timed out.'
    }
    return $task.GetAwaiter().GetResult()
}
function Assert-AllowedUri([Uri]$uri) {
    if ($uri.Scheme -cne 'https' -or $uri.Port -ne 443 -or
        $uri.UserInfo -or $uri.DnsSafeHost -notin $AllowedHosts) {
        throw 'The release redirected to an unexpected download host.'
    }
}
function Open-Response([Uri]$uri) {
    for ($i=0; $i -lt 6; $i++) {
        Assert-AllowedUri $uri
        $task = $client.GetAsync($uri,[Net.Http.HttpCompletionOption]::ResponseHeadersRead,$script:TokenSource.Token)
        $response = Wait-Task $task
        $code = [int]$response.StatusCode
        if ($code -in @(301,302,303,307,308)) {
            $location = $response.Headers.Location
            $response.Dispose()
            if (-not $location) { throw 'GitHub returned an invalid redirect.' }
            $uri = [Uri]::new($uri,$location)
        } elseif ($response.IsSuccessStatusCode) {
            return $response
        } else {
            $response.Dispose()
            throw "GitHub returned HTTP $code. The repository must have a public, published release."
        }
    }
    throw 'Too many redirects while contacting GitHub.'
}
function Copy-Bounded([Uri]$uri,[IO.Stream]$destination,[long]$limit,[long]$expected=0) {
    $response = Open-Response $uri
    $stream = $null
    try {
        if ($response.Content.Headers.ContentLength -gt $limit) { throw 'Download exceeds the allowed size.' }
        $stream = Wait-Task ($response.Content.ReadAsStreamAsync())
        $buffer = New-Object byte[] 65536
        $count = [long]0
        while ($true) {
            if ($script:TokenSource.IsCancellationRequested) { throw 'Download/check cancelled or timed out.' }
            $n = Wait-Task ($stream.ReadAsync($buffer,0,$buffer.Length,$script:TokenSource.Token))
            if ($n -eq 0) { break }
            $count += $n
            if ($count -gt $limit) { throw 'Download exceeds the allowed size.' }
            $destination.Write($buffer,0,$n)
            if ($expected -gt 0) {
                $progress.Value = [int][Math]::Min(1000,1000*$count/$expected)
                $statusLabel.Text = ('{0:N1} of {1:N1} MB downloaded. The installer will be verified first.' -f ($count/1MB),($expected/1MB))
                [Windows.Forms.Application]::DoEvents()
            }
        }
        if ($expected -gt 0 -and $count -ne $expected) { throw 'The installer download is incomplete.' }
    } finally {
        if ($stream) { $stream.Dispose() }
        $response.Dispose()
    }
}
function Get-Metadata([Uri]$uri) {
    $memory = New-Object IO.MemoryStream
    try {
        Copy-Bounded $uri $memory $MaxMeta
        return [Text.Encoding]::UTF8.GetString($memory.ToArray())
    } finally { $memory.Dispose() }
}
function Start-Operation {
    $script:Busy = $true
    $script:TokenSource = New-Object Threading.CancellationTokenSource
    $script:TokenSource.CancelAfter([TimeSpan]::FromMinutes(4))
    $check.Enabled = $false
    $download.Enabled = $false
    $close.Text = 'Cancel'
    [Windows.Forms.Application]::DoEvents()
}
function Complete-Operation {
    $script:TokenSource.Dispose()
    $script:TokenSource = $null
    $script:Busy = $false
    $check.Enabled = -not $script:SetupProcess
    $download.Enabled = ($null -ne $script:Release -and -not $script:SetupProcess)
    $close.Text = 'Close'
}
function Find-Release {
    if ($script:Busy -or $script:SetupProcess) { return }
    $script:Release = $null
    $progress.Value = 0
    $versionLabel.Text = 'Checking GitHub…'
    $statusLabel.Text = "Looking for the latest stable release of $Repo."
    Start-Operation
    try {
        $rel = (Get-Metadata "https://api.github.com/repos/$Repo/releases/latest") | ConvertFrom-Json
        if ($rel.draft -or $rel.prerelease -or $rel.tag_name -cnotmatch '^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$') {
            throw 'The release does not have a supported stable version.'
        }
        $version = ([string]$rel.tag_name).TrimStart('v')
        $name = "DesktopUI-Setup-$version.exe"
        $assets = @($rel.assets | Where-Object {$_.name -ceq $name})
        $sums = @($rel.assets | Where-Object {$_.name -ceq 'SHA256SUMS.txt'})
        if ($assets.Count -ne 1 -or $sums.Count -ne 1) { throw 'The release is missing a matching installer or checksum manifest.' }
        $asset = $assets[0]
        $size = [long]$asset.size
        if ($size -le 0 -or $size -gt $MaxInstaller) { throw 'The installer size is invalid.' }
        $script:Release = @{Version=$version;Tag=[string]$rel.tag_name;Name=$name;Size=$size;Digest=[string]$asset.digest}
        $versionLabel.Text = "DesktopUI $version"
        $statusLabel.Text = ('{0:N1} MB · Ready to download. Setup will install DesktopUI for your account and keep existing preferences.' -f ($size/1MB))
    } catch {
        $versionLabel.Text = 'No installer available'
        $statusLabel.Text = $_.Exception.Message
    } finally { Complete-Operation }
}
# Never recursively delete a directory selected only by its name.
function Assert-PlainDirectory([string]$Path) {
    $current = [IO.DirectoryInfo]::new([IO.Path]::GetFullPath($Path))
    $drive = [IO.DriveInfo]::new($current.Root.FullName)
    if ($drive.DriveType -notin @([IO.DriveType]::Fixed,[IO.DriveType]::Removable)) {
        throw 'Installer storage must be a local drive.'
    }
    while ($null -ne $current) {
        if (-not $current.Exists -or ($current.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Installer storage is missing or redirected. Choose a normal local temporary folder.'
        }
        $current = $current.Parent
    }
}
function Remove-InstallerStage([string]$Directory,[string]$InstallerName) {
    if (-not $Directory) { return }
    try {
        Assert-PlainDirectory $Directory
        $names = @('setup.part')
        if ($InstallerName -cmatch '^DesktopUI-Setup-[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?\.exe$') {
            $names += $InstallerName
        }
        foreach ($name in $names) {
            $path = Join-Path $Directory $name
            $item = Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
            if ($item -and -not $item.PSIsContainer -and -not ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                [IO.File]::Delete($path)
            }
        }
        # Leave unexpected files or nested directories untouched.
        [IO.Directory]::Delete($Directory,$false)
    } catch { Write-Verbose "Installer stage retained: $($_.Exception.Message)" }
}
function Invoke-ReleaseDownload {
    if ($script:Busy -or $script:SetupProcess -or -not $script:Release) { return }
    $r = $script:Release
    $dir = $null
    $started = $false
    $createdStage = $false
    $progress.Value = 0
    $statusLabel.Text = 'Obtaining the published checksum…'
    Start-Operation
    try {
        $base = "https://github.com/$Repo/releases/download/$($r.Tag)"
        $manifest = Get-Metadata "$base/SHA256SUMS.txt"
        $expected = @()
        foreach ($line in ($manifest -split '\r?\n')) {
            if ($line -match '^([a-fA-F0-9]{64})\s+\*?(.+)$' -and $Matches[2] -ceq $r.Name) {
                $expected += $Matches[1].ToLowerInvariant()
            }
        }
        if ($expected.Count -ne 1) { throw 'The matching SHA-256 checksum is missing or ambiguous.' }
        if ($r.Digest -and $r.Digest -ine "sha256:$($expected[0])") { throw 'GitHub asset digest does not match the manifest.' }
        Assert-PlainDirectory ([IO.Path]::GetTempPath())
        $dir = Join-Path ([IO.Path]::GetTempPath()) ('DesktopUI-WebInstaller-' + [Guid]::NewGuid().ToString('N'))
        if (Test-Path -LiteralPath $dir) { throw 'Installer staging directory already exists.' }
        [IO.Directory]::CreateDirectory($dir) | Out-Null
        $createdStage = $true
        Assert-PlainDirectory $dir
        $part = Join-Path $dir 'setup.part'
        $file = [IO.File]::Open($part,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
        try { Copy-Bounded "$base/$($r.Name)" $file $r.Size $r.Size }
        finally { $file.Dispose() }
        if ($script:TokenSource.IsCancellationRequested) { throw 'Download cancelled.' }
        $statusLabel.Text = 'Checking installer SHA-256…'
        [Windows.Forms.Application]::DoEvents()
        $actual = (Get-FileHash -LiteralPath $part -Algorithm SHA256).Hash
        if ($actual -ine $expected[0]) { throw 'Checksum mismatch. The installer was not opened.' }
        if ($script:TokenSource.IsCancellationRequested) { throw 'Download cancelled.' }
        $path = Join-Path $dir $r.Name
        [IO.File]::Move($part,$path)
        # Check the actual final executable and deny write/delete sharing
        # until Windows has opened it.
        Assert-PlainDirectory $dir
        $finalItem = Get-Item -LiteralPath $path -Force
        if ($finalItem.PSIsContainer -or ($finalItem.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Installer file was redirected.'
        }
        $held = [IO.File]::Open($path,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
        try {
            if ($held.Length -ne $r.Size) { throw 'Installer size changed before launch.' }
            $hash = [Security.Cryptography.SHA256]::Create()
            try { $finalHash = ([BitConverter]::ToString($hash.ComputeHash($held))).Replace('-','') }
            finally { $hash.Dispose() }
            if ($finalHash -ine $expected[0]) { throw 'Installer changed before launch.' }
            if ($script:TokenSource.IsCancellationRequested) { throw 'Download cancelled.' }
            $script:SetupProcess = Start-Process -FilePath $path -ArgumentList '/NORESTART' -PassThru
        } finally { $held.Dispose() }
        $script:SetupDirectory = $dir
        $script:SetupFileName = $r.Name
        $started = $true
        $versionLabel.Text = 'Setup opened'
        $statusLabel.Text = 'Follow the setup wizard. You can close this window after setup exits.'
        $timer.Start()
    } catch {
        $versionLabel.Text = 'Download not completed'
        $statusLabel.Text = $_.Exception.Message
    } finally {
        if ($createdStage -and -not $started) { Remove-InstallerStage $dir $r.Name }
        Complete-Operation
    }
}
$timer = New-Object Windows.Forms.Timer
$timer.Interval = 500
$timer.Add_Tick({
    if ($script:SetupProcess -and $script:SetupProcess.HasExited) {
        $code = $script:SetupProcess.ExitCode
        $script:SetupProcess.Dispose()
        $script:SetupProcess = $null
        $timer.Stop()
        if ($script:SetupDirectory) { Remove-InstallerStage $script:SetupDirectory $script:SetupFileName }
        $script:SetupDirectory = $null
        $script:SetupFileName = $null
        if ($code -eq 0) {
            $versionLabel.Text = 'Setup finished'
            $statusLabel.Text = 'Open DesktopUI from the Start menu if it is not running.'
        } else {
            $versionLabel.Text = 'Setup did not finish'
            $statusLabel.Text = "Setup exited with code $code. You can try again."
        }
        $check.Enabled = $true
        $download.Enabled = ($null -ne $script:Release)
    }
})
$check.Add_Click({Find-Release})
$download.Add_Click({Invoke-ReleaseDownload})
$close.Add_Click({
    if ($script:Busy) {
        $script:TokenSource.Cancel()
        $statusLabel.Text = 'Cancelling…'
    } elseif ($script:SetupProcess) {
        $statusLabel.Text = 'Setup is still running. Please finish or cancel it first.'
    } else { $form.Close() }
})
$form.Add_FormClosing({
    param($eventSource,$closingEvent)
    if ($script:Busy) {
        $closingEvent.Cancel = $true
        $script:TokenSource.Cancel()
    } elseif ($script:SetupProcess) {
        $closingEvent.Cancel = $true
    }
})
$form.Add_Shown({Find-Release})
try { [void]$form.ShowDialog() }
finally {$timer.Dispose();$client.Dispose();$form.Dispose()}
