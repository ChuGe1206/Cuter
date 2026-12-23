# End-to-end scrolling capture test (unattended).
#
# Keep this file pure ASCII. Windows PowerShell 5.1 parses BOM-less .ps1 files as ANSI
# (GBK), so non-ASCII comments can swallow newlines and merge the next code line into
# the comment. The symptom is a variable that unexpectedly becomes $null.
#
# It performs the flow a real user does:
#   1. open a scrollable target window (Notepad + 300 lines of text);
#   2. press global hotkey Alt+S to make Cuter enter scrolling-capture mode;
#   3. drag a selection in Notepad and press Enter to start collecting;
#   4. send real wheel input to scroll Notepad down;
#   5. activate the control panel and press Enter (Done);
#   6. assert that the saved long image is much taller than the selection and just as wide.
#
# All probe output is ASCII so console code pages cannot corrupt it; title fragments are
# assembled from code points.
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Set-Location $root

Add-Type -Path (Join-Path $root 'tools\probe\CuterInputProbe.cs')

function Say($m) { Write-Host $m }

# Any failure must clean up processes and config: a leftover cuter would hold Alt+S and
# make the next run fail with the unrelated symptom "overlay never appears".
trap {
    Write-Host "FAILED: $($_.Exception.Message)"
    Get-Process cuter -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    # Build these paths here: if the script throws early, the variables below may not exist
    # yet, and referencing them in trap would throw again and hide the real error.
    $cfg = Join-Path $env:APPDATA 'Cuter\config.toml'
    if ($configBackup -and (Test-Path $configBackup)) { Copy-Item $configBackup $cfg -Force }
    exit 1
}

# Timestamp the backup so every run keeps its own copy and never overwrites an earlier one.
# A fixed name would chain-overwrite: a default config left by a failed first run could be
# saved as the "user config" on the second run, permanently replacing the real one.
$configBackup = Join-Path $env:TEMP ("cuter-config-backup-{0}.toml" -f (Get-Date -Format 'yyyyMMdd-HHmmss'))

# Try to put this thread in physical-pixel coordinates (success depends on the host;
# Awareness() is checked below).
[CuterInputProbe]::SetPhysicalDpiAwareness() | Out-Null
$awareness = [CuterInputProbe]::Awareness()
Say "probe thread awareness = $awareness (0=unaware, 1=system, 2=per-monitor); screen=$([CuterInputProbe]::ScreenSize())"

# Title fragments for the target and control windows (built from code points).
$titleShot = [string]([char]0x622A) + [char]0x56FE                       # overlay: "Cuter " + jietu
$titleScroll = [string]([char]0x6EDA) + [char]0x52A8 + [char]0x622A + [char]0x5C4F  # scroll panel title

$configPath = Join-Path $env:APPDATA 'Cuter\config.toml'
$outDir = Join-Path $root 'target\e2e\scroll'
$noteFile = Join-Path $env:TEMP 'cuter-scroll-target.txt'

# ---------- 0. Clean up + back up the old config ----------
# A leftover cuter instance owns Alt+S: a new instance cannot register it, so pressing
# Alt+S never shows the new instance's overlay. Clear old instances first.
$stale = @(Get-Process cuter -ErrorAction SilentlyContinue)
if ($stale.Count -gt 0) {
    Say "killing $($stale.Count) stale cuter process(es) - they would steal the Alt+S hotkey"
    $stale | Stop-Process -Force
    Start-Sleep -Milliseconds 500
}
Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

if (Test-Path $configPath) { Copy-Item $configPath $configBackup -Force; Say "config backed up to $configBackup" }
New-Item -ItemType Directory -Force -Path (Split-Path $configPath) | Out-Null
Remove-Item $outDir -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

$config = @"
[general]
start_in_tray = true
close_to_tray = true

[capture]
hide_own_windows = true
delay_ms = 0
play_sound = false
include_cursor = false
# Snapping off (both kinds): this probe compares an EXACT selection against the saved image.
auto_detect_windows = false
snap_controls = false
show_magnifier = false

[save]
dir = '$outDir'
format = "png"
auto_save = true
ask_path_on_save = false
auto_copy = false
reveal_after_save = false

[ocr]
auto_after_capture = false
engine = "disabled"

[scroll]
interval_ms = 150
max_height = 20000
min_offset = 2
max_offset = 1200
"@
# Windows paths in TOML must be literal strings (single quotes). In double quotes `\C` is
# an invalid escape, so the parser rejects the whole config, the app renames it to
# config.toml.bak and falls back to defaults, and the test silently loses every setting.
Set-Content -Path $configPath -Value $config -Encoding UTF8
Remove-Item (Join-Path (Split-Path $configPath) 'config.toml.bak') -Force -ErrorAction SilentlyContinue
Say "config written: $configPath"

# ---------- 1. Target window: Notepad + 300 lines ----------
$lines = 1..300 | ForEach-Object { "SCROLL E2E LINE {0:D4} ----------------" -f $_ }
Set-Content -Path $noteFile -Value $lines -Encoding UTF8
$notepad = Start-Process notepad.exe -ArgumentList $noteFile -PassThru
Start-Sleep -Seconds 2
$npHwnd = [CuterInputProbe]::FindWindow([uint32]$notepad.Id, 'cuter-scroll-target')
if ($npHwnd -eq [IntPtr]::Zero) { $npHwnd = [CuterInputProbe]::FindWindow([uint32]$notepad.Id, 'Notepad') }
if ($npHwnd -eq [IntPtr]::Zero) { throw 'notepad window not found' }
# Place it at a fixed spot. Position and size use probe units, the same units used later
# when reading rectangles back.
[CuterInputProbe]::MoveWindow($npHwnd, 100, 100, 900, 700, $true) | Out-Null
Start-Sleep -Milliseconds 500
$npRect = @(([CuterInputProbe]::Describe($npHwnd)) -split '\|')
$npX = [int]$npRect[1]; $npY = [int]$npRect[2]; $npW = [int]$npRect[3]; $npH = [int]$npRect[4]
Say "notepad: hwnd=$($npRect[0]) x=$npX y=$npY w=$npW h=$npH"

# Selection: a patch inside Notepad's client area, clear of the title bar, borders and
# the 8 px snap tolerance.
$selLeft = $npX + 30
$selTop = $npY + 70
$selRight = $npX + $npW - 30
$selBottom = $npY + $npH - 30
$selW = $selRight - $selLeft
$selH = $selBottom - $selTop
Say "selection(probe units): ($selLeft,$selTop)-($selRight,$selBottom) = ${selW}x${selH}"
if ($selW -le 0 -or $selH -le 0) { throw 'selection is degenerate - variable got clobbered?' }

# ---------- 1b. Reference image: a plain capture of the same region ----------
# The first $selH rows of the long image must match it pixel for pixel (a blinking caret
# causes only a fraction of mean deviation); otherwise stitching started wrong, which
# merely checking "the height grew" would never reveal.
$refPath = Join-Path $outDir 'reference.png'
& (Join-Path $root 'target\release\cuter.exe') --region "$selLeft,$selTop,$selW,$selH" --out $refPath | Out-Null
if (-not (Test-Path $refPath)) { throw "reference capture failed: $refPath" }
Say "reference capture: $refPath = ${selW}x${selH}"

# ---------- 2. Launch Cuter and press Alt+S for scrolling capture ----------
# stderr is saved: start_scroll logs the real capture region, hard evidence when the
# selection and captured pixels disagree.
$logPath = Join-Path $outDir 'cuter-stderr.log'
$cuter = Start-Process (Join-Path $root 'target\release\cuter.exe') -PassThru -RedirectStandardError $logPath
Start-Sleep -Seconds 2

# Fail fast: if the app rejects our config it renames it to config.toml.bak and falls back
# to defaults. Without this check the test could "pass" with auto_save and the save folder
# all silently inactive.
$rejected = Join-Path (Split-Path $configPath) 'config.toml.bak'
if (Test-Path $rejected) { throw "app rejected the test config (found $rejected) - check TOML syntax/values" }
Say "config accepted by the app"

[CuterInputProbe]::Activate($npHwnd) | Out-Null

[CuterInputProbe]::AltKey(0x53)   # Alt+S
$overlay = [IntPtr]::Zero
foreach ($i in 1..40) {
    Start-Sleep -Milliseconds 250
    $overlay = [CuterInputProbe]::FindWindow([uint32]$cuter.Id, $titleShot)
    if ($overlay -ne [IntPtr]::Zero) { break }
}
if ($overlay -eq [IntPtr]::Zero) { throw 'overlay did not appear after Alt+S' }
$oRect = @(([CuterInputProbe]::Describe($overlay)) -split '\|')
Say "overlay: hwnd=$($oRect[0]) x=$($oRect[1]) y=$($oRect[2]) w=$($oRect[3]) h=$($oRect[4])"

# Probe-unit to physical-pixel factor. Without DPI awareness window coordinates are scaled.
$dpi = [CuterInputProbe]::DpiOf($overlay)
$factor = 1.0
if ($awareness -eq 0 -and $dpi -gt 0) { $factor = $dpi / 96.0 }
Say "overlay dpi=$dpi -> probe-unit-to-physical factor=$factor"
Say "overlay physical size = $([int]([int]$oRect[3] * $factor))x$([int]([int]$oRect[4] * $factor))"

# The overlay window rectangle and client area do not coincide: Windows gives it a one
# pixel non-client top edge while egui uses CLIENT coordinates throughout. A cursor at
# screen y=170 therefore selects row 169 of the frozen frame. Measure this inset; it
# determines which long-image row is aligned with the reference.
$clientInfo = @(([CuterInputProbe]::ClientInfo($overlay)) -split '\|')
$clientOrigin = @($clientInfo[0] -split ',')
$insetX = [int]$clientOrigin[0] - [int]$oRect[1]
$insetY = [int]$clientOrigin[1] - [int]$oRect[2]
Say "overlay client origin=($($clientOrigin[0]),$($clientOrigin[1])) size=$($clientInfo[1]) -> inset=($insetX,$insetY)"

# ---------- 3. Drag the selection + press Enter to start collecting ----------
# Just after appearing, the overlay is still being moved onto the monitor work area, so
# a synthetic drag then was recorded as a tiny region (an 840x600 drag yielded 140x100,
# with the logged start x near the drag END). Wait for it to settle before dragging.
Start-Sleep -Milliseconds 900
[CuterInputProbe]::Drag($selLeft, $selTop, $selRight, $selBottom)
Start-Sleep -Milliseconds 400
[CuterInputProbe]::Key(0x0D)   # Enter
Say "dragged selection and pressed Enter"

$panel = [IntPtr]::Zero
foreach ($round in 1..3) {
    foreach ($i in 1..24) {
        Start-Sleep -Milliseconds 250
        $panel = [CuterInputProbe]::FindWindow([uint32]$cuter.Id, $titleScroll)
        if ($panel -ne [IntPtr]::Zero) { break }
    }
    if ($panel -ne [IntPtr]::Zero) { break }
    # The overlay occasionally swallows the first drag or Enter: redo the selection once.
    Say "scroll control window missing (round $round) - retrying the selection"
    [CuterInputProbe]::Activate($overlay) | Out-Null
    [CuterInputProbe]::Drag($selLeft, $selTop, $selRight, $selBottom)
    Start-Sleep -Milliseconds 400
    [CuterInputProbe]::Key(0x0D)
}
if ($panel -eq [IntPtr]::Zero) { throw 'scroll control window did not appear' }
$pRect = @(([CuterInputProbe]::Describe($panel)) -split '\|')
Say "scroll panel: hwnd=$($pRect[0]) x=$($pRect[1]) y=$($pRect[2]) w=$($pRect[3]) h=$($pRect[4])"

# The control window must not overlap the capture region or it is stitched into every
# frame (both rectangles use the same units and can be compared directly).
$pL = [int]$pRect[1]; $pT = [int]$pRect[2]
$pR = $pL + [int]$pRect[3]; $pB = $pT + [int]$pRect[4]
$overlap = ($pL -lt $selRight) -and ($selLeft -lt $pR) -and ($pT -lt $selBottom) -and ($selTop -lt $pB)
Say "panel rect=($pL,$pT)-($pR,$pB) selection=($selLeft,$selTop)-($selRight,$selBottom) overlap=$overlap"
if ($overlap) { throw 'control panel overlaps the captured region' }

# ---------- 4. Real wheel scrolling ----------
[CuterInputProbe]::Activate($npHwnd) | Out-Null
[CuterInputProbe]::MoveTo($selLeft + 40, $selTop + 60) | Out-Null
foreach ($i in 1..14) {
    [CuterInputProbe]::Wheel(-1)
    Start-Sleep -Milliseconds 150
}
Say "scrolled 14 wheel clicks down"
Start-Sleep -Seconds 2

# ---------- 4b. reverse: scroll back up ----------
# The document starts at the top, so this cannot add rows above the first frame - what it
# proves is that the reverse path prepends *nothing wrong*: the stitched image must keep its
# exact width, still be much taller than the selection, and its first rows must still equal
# the baseline screenshot taken before any scrolling.
foreach ($i in 1..5) {
    [CuterInputProbe]::Wheel(1)
    Start-Sleep -Milliseconds 250
}
Say "scrolled 5 wheel clicks back up (reverse path)"
Start-Sleep -Seconds 2

# ---------- 5. Finish ----------
[CuterInputProbe]::Activate($panel) | Out-Null
[CuterInputProbe]::Key(0x0D)   # Enter = finish
Start-Sleep -Seconds 3
Say "panel after finish: $([CuterInputProbe]::Describe([CuterInputProbe]::FindWindow([uint32]$cuter.Id, $titleScroll)))"

# ---------- 6. Content assertions ----------
# PNG IHDR width/height are big-endian 4-byte fields; parse the file header directly.
$pngs = Get-ChildItem $outDir -Filter *.png -ErrorAction SilentlyContinue | Where-Object { $_.Name -ne 'reference.png' }
if (-not $pngs) { throw "no stitched png was written to $outDir" }
$png = $pngs | Sort-Object LastWriteTime -Descending | Select-Object -First 1
$bytes = [System.IO.File]::ReadAllBytes($png.FullName)
$w = [int]$bytes[16] * 16777216 + [int]$bytes[17] * 65536 + [int]$bytes[18] * 256 + [int]$bytes[19]
$h = [int]$bytes[20] * 16777216 + [int]$bytes[21] * 65536 + [int]$bytes[22] * 256 + [int]$bytes[23]
$expectW = [int]($selW * $factor)
$expectH = [int]($selH * $factor)
Say "saved: $($png.Name) = ${w}x${h} ($($png.Length) bytes)"
Say "expected physical selection: ${expectW}x${expectH}"

# Pixel-by-pixel comparison (System.Drawing is available in Windows PowerShell).
Add-Type -AssemblyName System.Drawing
$stitched = [System.Drawing.Bitmap]::FromFile($png.FullName)
$reference = [System.Drawing.Bitmap]::FromFile($refPath)

# Mean absolute deviation: sample at (x,y), comparing the same positions across a
# candidate vertical offset between the two images.
function Get-MeanDeviation($a, $b, $ay, $by, $rows) {
    $sum = 0.0; $n = 0
    for ($y = 0; $y -lt $rows; $y += 2) {
        for ($x = 0; $x -lt $a.Width; $x += 4) {
            $pa = $a.GetPixel($x, $ay + $y)
            $pb = $b.GetPixel($x, $by + $y)
            $sum += [math]::Abs($pa.R - $pb.R) + [math]::Abs($pa.G - $pb.G) + [math]::Abs($pa.B - $pb.B)
            $n += 3
        }
    }
    return $sum / [math]::Max($n, 1)
}

if ($h -ge $expectH) {
    # The first $expectH rows of the long image should match the reference pixel for pixel,
    # shifted only by the client-area inset.
    $devTop = Get-MeanDeviation $stitched $reference $insetY 0 $expectH
    Say ("deviation(stitched top+inset vs plain capture) = {0:N3}" -f $devTop)

    # If the tail also equals the reference, the "stitch" merely copied the last screen.
    $appended = $h - $expectH
    $devDup = -1.0
    if ($appended -gt 20) {
        $devDup = Get-MeanDeviation $stitched $reference ($appended + $insetY) 0 $expectH
        Say ("deviation(stitched tail vs plain capture) = {0:N3}  (appended {1} px)" -f $devDup, $appended)
    }
    $stitched.Dispose(); $reference.Dispose()

    if ($devTop -gt 3.0) {
        throw "stitched top band does not match the plain capture (dev=$devTop, inset=$insetY)"
    }
    if ($devDup -ge 0 -and $devDup -lt 3.0) { throw "stitched tail is a duplicate of the first screenful (dev=$devDup)" }
} else {
    $stitched.Dispose(); $reference.Dispose()
}

# Cleanup: stop processes and restore the config.
Stop-Process -Id $cuter.Id -Force -ErrorAction SilentlyContinue
Stop-Process -Id $notepad.Id -Force -ErrorAction SilentlyContinue
if (Test-Path $configBackup) { Copy-Item $configBackup $configPath -Force } else { Remove-Item $configPath -Force -ErrorAction SilentlyContinue }

if ([math]::Abs($w - $expectW) -gt 3) { throw "width mismatch: stitched $w vs selected $expectW" }
if ($h -le $expectH) { throw "height did not grow: $h <= $expectH" }
Say "PASS: stitched ${w}x${h} starts with the exact selected content and is $([math]::Round($h / $expectH, 2))x taller"
