$ErrorActionPreference = "Stop"

$account = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if ($account.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw "Run this test without administrator privileges so WebView2 accepts EdgeDriver's startup flags."
}
$data = (Resolve-Path -LiteralPath $env:TICKETD_SMOKE_DATA).Path
$env:TICKETD_TEST_WORKSPACE = Join-Path $data "workspace.sqlite3"
$env:TICKETD_SMOKE_CLI = (Resolve-Path "target/debug/ticketd.exe").Path
$env:TICKETD_SMOKE_DESKTOP = (Resolve-Path "target/debug/ticketd-desktop.exe").Path
$env:TICKETD_SMOKE_WEBVIEW_PROFILE = Join-Path $data "webview2"
$env:MSEDGEDRIVER_TELEMETRY_OPTOUT = "1"

# Read the installed WebView2 Runtime version, which can differ from Edge.
$client = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
$runtime = @(
    "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$client",
    "HKCU:\Software\Microsoft\EdgeUpdate\Clients\$client"
) | ForEach-Object {
    Get-ItemPropertyValue -Path $_ -Name pv -ErrorAction SilentlyContinue
} | Where-Object { $_ -match "^[1-9][0-9]*\.[0-9]+\.[0-9]+\.[0-9]+$" } | Select-Object -First 1
if (!$runtime) { throw "The hosted runner has no registered WebView2 Runtime." }

$archive = Join-Path $data "edgedriver_win64.zip"
Invoke-WebRequest -Uri "https://msedgedriver.microsoft.com/$runtime/edgedriver_win64.zip" -OutFile $archive
Expand-Archive $archive (Join-Path $data "edge")
$edgeDriver = Join-Path $data "edge/msedgedriver.exe"
$signature = Get-AuthenticodeSignature $edgeDriver
if ($signature.Status -ne "Valid" -or $signature.SignerCertificate.Subject -notmatch "CN=Microsoft Corporation(?:,|$)") {
    throw "EdgeDriver did not have a valid Microsoft signature."
}
$driverVersion = (Get-Item $edgeDriver).VersionInfo.ProductVersion
if ($driverVersion -notmatch "^$([regex]::Escape($runtime))(?:\s|$)") {
    throw "EdgeDriver version '$driverVersion' differs from WebView2 Runtime $runtime."
}
Write-Host "WebView2 Runtime and EdgeDriver $runtime"

$driver = Start-Process -FilePath (Get-Command tauri-driver).Source `
    -ArgumentList @("--native-driver", ('"{0}"' -f $edgeDriver)) `
    -RedirectStandardOutput native-tagging-driver.log `
    -RedirectStandardError native-tagging-driver.err `
    -PassThru
try {
    $deadline = (Get-Date).AddSeconds(15)
    while ($true) {
        $driver.Refresh()
        if ($driver.HasExited) { throw "tauri-driver exited with status $($driver.ExitCode)." }
        try {
            Invoke-WebRequest -Uri "http://127.0.0.1:4444/status" -TimeoutSec 2 | Out-Null
            break
        } catch {
            if ((Get-Date) -ge $deadline) { throw }
            Start-Sleep -Milliseconds 250
        }
    }
    node tests/native/tagging.mjs
    if ($LASTEXITCODE -ne 0) { throw "Native tagging exited with status $LASTEXITCODE." }
} finally {
    $driver.Refresh()
    if (!$driver.HasExited) {
        # Terminate the driver tree if a failed WebDriver session left children.
        taskkill /PID $driver.Id /T /F
    }
}
