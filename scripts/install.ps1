# Installs x-agents on Windows 10 or 11. In PowerShell:
#   irm https://github.com/@NOI@/releases/latest/download/install.ps1 | iex
#
# The app has no paid Microsoft certificate yet. Windows shows SmartScreen for unsigned files downloaded in a browser,
# but not for files downloaded with this command. After that, the app updates itself.
& {
    $ErrorActionPreference = 'Stop'
    # The progress bar makes downloads many times slower in Windows PowerShell 5.1.
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072

    if ($env:OS -ne 'Windows_NT') { throw 'This command is for Windows. On a Mac, use install.sh.' }
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'X Agents needs 64-bit Windows.' }

    $url = 'https://github.com/@NOI@/releases/download/v@BAN@/x-agents-setup.exe'
    $file = Join-Path ([IO.Path]::GetTempPath()) ('x-agents-setup-' + [Guid]::NewGuid().ToString('N') + '.exe')
    try {
        Write-Host 'Downloading X Agents @BAN@ (@MB@ MB)...'
        Invoke-WebRequest -Uri $url -OutFile $file -UseBasicParsing
        if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne '@SHA@') {
            throw 'The download is damaged. Please run the command again.'
        }
        Write-Host 'Installing...'
        # Not Start-Process -Wait: that would also wait for the app the installer opens.
        $start = New-Object Diagnostics.ProcessStartInfo $file
        $start.UseShellExecute = $false
        # The installer writes why it failed here instead of opening a window.
        $start.EnvironmentVariables['X_AGENTS_SETUP_LOG'] = "$file.txt"
        $setup = [Diagnostics.Process]::Start($start)
        $setup.WaitForExit()
        if ($setup.ExitCode -ne 0) {
            $why = Get-Content -LiteralPath "$file.txt" -Raw -Encoding UTF8 -ErrorAction SilentlyContinue
            throw ('The installer stopped before it finished (0x{0:X}). {1}' -f $setup.ExitCode, $why)
        }
        Write-Host 'Done. X Agents is open, and it is in the Start menu.'
    } finally {
        Remove-Item -LiteralPath $file, "$file.txt" -Force -ErrorAction SilentlyContinue
    }
}
