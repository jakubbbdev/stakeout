# Installs the latest stakeout release and adds it to the user's PATH.
# Set $env:INSTALL_DIR to choose another directory.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $machine = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    $arch = switch ($machine) {
        'AMD64' { 'x86_64' }
        'ARM64' { 'aarch64' }
        default { throw "Unsupported architecture: $machine" }
    }
    $dir = if ($env:INSTALL_DIR) { $env:INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\stakeout' }
    $archive = "stakeout-$arch-pc-windows-msvc.zip"
    $url = 'https://github.com/jakubbbdev/stakeout/releases/latest/download'
    $temp = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
    New-Item -ItemType Directory -Path $temp | Out-Null

    try {
        Write-Host "Downloading $archive"
        $file = Join-Path $temp $archive
        Invoke-WebRequest -UseBasicParsing "$url/$archive" -OutFile $file
        Invoke-WebRequest -UseBasicParsing "$url/$archive.sha256" -OutFile "$file.sha256"
        $expected = ((Get-Content "$file.sha256" -Raw).Trim() -split '\s+')[0]
        if ((Get-FileHash $file -Algorithm SHA256).Hash -ne $expected) { throw 'Checksum mismatch' }

        Expand-Archive $file -DestinationPath $temp
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
        Copy-Item (Join-Path $temp 'stakeout.exe') $dir -Force
    } finally {
        Remove-Item $temp -Recurse -Force
    }

    # Read the raw value so that entries such as %USERPROFILE% are kept as they are.
    $key = Get-Item 'HKCU:\Environment'
    $path = $key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    if (($path -split ';') -notcontains $dir) {
        $entries = @($path -split ';' | Where-Object { $_ }) + $dir
        Set-ItemProperty 'HKCU:\Environment' -Name Path -Value ($entries -join ';') -Type ExpandString
        # Changing any variable through this API tells running programs to reload the environment.
        [Environment]::SetEnvironmentVariable('STAKEOUT_INSTALL', '1', 'User')
        [Environment]::SetEnvironmentVariable('STAKEOUT_INSTALL', $null, 'User')
    }
    if (($env:Path -split ';') -notcontains $dir) { $env:Path = "$env:Path;$dir" }
    Write-Host "Installed stakeout to $dir"
    Write-Host 'Run "stakeout --demo" to try it.'
}
