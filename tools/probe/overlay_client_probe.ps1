# Standalone check: do the overlay window (an egui multi-viewport window) rectangle and
# its client area coincide?
#
# Background: during end-to-end testing, dragging from screen (130,170) made the app log
# a region starting at (130,169). egui uses CLIENT coordinates, so a one-row inset of the
# client area inside the window rectangle produces exactly that off-by-one result.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Set-Location $root
Add-Type -Path (Join-Path $root 'tools\probe\CuterInputProbe.cs')
[CuterInputProbe]::SetPhysicalDpiAwareness() | Out-Null

$title = [string]([char]0x622A) + [char]0x56FE
Get-Process cuter -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300

$p = Start-Process (Join-Path $root 'target\release\cuter.exe') -ArgumentList '--capture' -PassThru
$hwnd = [IntPtr]::Zero
foreach ($i in 1..40) {
    Start-Sleep -Milliseconds 250
    $hwnd = [CuterInputProbe]::FindWindow([uint32]$p.Id, $title)
    if ($hwnd -ne [IntPtr]::Zero) { break }
}
if ($hwnd -eq [IntPtr]::Zero) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; throw 'overlay not found' }

Start-Sleep -Milliseconds 500
Write-Host "window rect  : $([CuterInputProbe]::Describe($hwnd))"
Write-Host "client origin: $([CuterInputProbe]::ClientInfo($hwnd))"
Write-Host "dpi          : $([CuterInputProbe]::DpiOf($hwnd))"

Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
