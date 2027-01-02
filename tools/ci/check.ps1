# Everything that must pass before a commit.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\tools\ci\check.ps1
#   ... -WithProbes      # also run the desktop probes (run_all.ps1 -Quick)
#
# It exists because "run clippy / tests / the i18n check" was three separate commands that had
# to be remembered, and forgetting one has already cost this project real bugs. Every step
# reports its verdict and the script exits non-zero if any step failed.
#
# ASCII only (see tools/probe/README.md for why).
param(
    [switch]$WithProbes,
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Set-Location $root

# Resolve a Python interpreter once. Nothing here is tied to one machine: an explicit
# $env:CUTER_PYTHON wins, then whatever `python` is on PATH, then the `py` launcher, then the
# runtime that ships with the agent harness, then a per-user Python install.
#
# Existing is not enough of a test: on Windows `python` on PATH is often the Store alias stub,
# which exists, prints nothing and exits 9009. So every candidate has to answer `--version`.
function Resolve-Python {
    $candidates = @(
        $env:CUTER_PYTHON,
        (Get-Command python -ErrorAction SilentlyContinue | Select-Object -First 1).Source,
        (Get-Command py -ErrorAction SilentlyContinue | Select-Object -First 1).Source,
        (Join-Path $env:USERPROFILE '.dsh\dsh-runtimes\dsh-primary-runtime\dependencies\python\python.exe')
    ) | Where-Object { $_ -and (Test-Path $_) }
    $programs = Join-Path $env:LOCALAPPDATA 'Programs\Python'
    if (Test-Path $programs) {
        $candidates += @(Get-ChildItem $programs -Filter 'python.exe' -Recurse -ErrorAction SilentlyContinue |
            Select-Object -First 3 | ForEach-Object { $_.FullName })
    }
    foreach ($candidate in $candidates) {
        $previous = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        try {
            $version = & $candidate --version 2>&1 | Select-Object -First 1
            $code = $LASTEXITCODE
        } catch {
            $version = $null
            $code = -1
        } finally {
            $ErrorActionPreference = $previous
        }
        if ($code -eq 0 -and "$version" -match 'Python 3\.(1[1-9]|[2-9][0-9])') { return $candidate }
    }
    return $null
}

$script:python = Resolve-Python
if (-not $script:python) { throw 'no usable Python 3.11+ found; set CUTER_PYTHON to an interpreter' }
Write-Host ("== python: {0}" -f $script:python)

$script:failed = @()
function Step([string]$name, [scriptblock]$body) {
    Write-Host ("== {0}" -f $name)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    # cargo writes its progress to stderr; with ErrorActionPreference=Stop PowerShell would
    # treat that as a fatal error. A step that throws is a failure too.
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $errorText = $null
    # Never inherit a previous step's exit code. A native command must set it again.
    $global:LASTEXITCODE = 0
    try {
        & $body
    } catch {
        $errorText = $_.Exception.Message
    } finally {
        $ErrorActionPreference = $previous
    }
    $exitCode = $LASTEXITCODE
    $sw.Stop()
    if ($null -ne $errorText -or ($null -ne $exitCode -and $exitCode -ne 0)) {
        $why = if ($null -ne $errorText) { $errorText } else { "exit $exitCode" }
        $script:failed += ("{0} ({1})" -f $name, $why)
        Write-Host ("   FAILED in {0:N1}s: {1}" -f $sw.Elapsed.TotalSeconds, $why)
    } else {
        Write-Host ("   ok ({0:N1}s)" -f $sw.Elapsed.TotalSeconds)
    }
}

# 1. Formatting is enforced by CI; check without rewriting.
Step 'cargo fmt (workspace, --check)' {
    cmd /c "cargo fmt --all --check 2>&1" | Select-Object -Last 3
}

# 2. Lints. The project ships with zero warnings, so -D warnings is the gate.
Step 'clippy (workspace, -D warnings)' {
    cmd /c "cargo clippy --workspace --all-targets -- -D warnings 2>&1" | Select-Object -Last 3
}

# 2. Unit tests. These are all headless, so CI can run them too.
Step 'cargo test (workspace)' {
    cmd /c "cargo test --workspace 2>&1" | Select-String 'test result' | ForEach-Object { $_.Line }
}

# 3. i18n table completeness. en_table.py needs target\i18n-keys.json, which is generated
# and gitignored, so extract first. It returns non-zero for MISSING entries. UNUSED entries
# are printed but are not fatal (known false positives: runtime lookups such as theme names).
# Any failed process, missing input, traceback or absent success line fails this step.
Step 'i18n table (extract keys, no missing translations)' {
    $python = $script:python
    $env:PYTHONIOENCODING = 'utf-8'

    $extractOut = & $python tools\i18n\extract_keys.py 2>&1
    $extractCode = $LASTEXITCODE
    $extractOut | ForEach-Object { Write-Host "$_" }
    $extractTraceback = $extractOut | Select-String 'Traceback \(most recent call last\):'
    if ($extractCode -ne 0 -or $null -ne $extractTraceback) {
        throw "i18n key extraction failed (exit $extractCode)"
    }
    $keysPath = Join-Path $root 'target\i18n-keys.json'
    if (-not (Test-Path -LiteralPath $keysPath -PathType Leaf)) {
        throw 'i18n key extraction produced no target\i18n-keys.json'
    }

    $out = & $python tools\i18n\en_table.py 2>&1
    $tableCode = $LASTEXITCODE
    $out | ForEach-Object { Write-Host "$_" }
    $tableTraceback = $out | Select-String 'Traceback \(most recent call last\):'
    if ($tableCode -ne 0 -or $null -ne $tableTraceback) {
        throw "i18n table check failed (exit $tableCode)"
    }
    if ($out | Select-String '^MISSING \d+ translations:') {
        throw 'i18n table reported missing translations'
    }
    if (-not ($out | Select-String '^entries: \d+\s*$')) {
        throw 'i18n table check did not report an entry count (did it actually run?)'
    }
}

# 3b. Documentation references. Docs rot silently: rename a file or renumber a section and the
# pointer stays, so the reader lands nowhere. check_refs.py treats every `path` and every
# "HANDOFF section N" reference as an assertion.
Step 'docs references (files and HANDOFF sections exist)' {
    $python = $script:python
    $env:PYTHONIOENCODING = 'utf-8'
    & $python tools\docs\check_refs.py
}

# 4. The release binary must build (that is what gets packaged).
if (-not $SkipBuild) {
    Step 'cargo build --release' {
        cmd /c "cargo build --release 2>&1" | Select-Object -Last 2
    }
}

# 5. Optional: the desktop probes. They need an interactive session (they synthesise real
# input and create real windows), so a headless CI runner CANNOT run them - that is why they
# are behind a switch here and absent from the GitHub workflow.
if ($WithProbes) {
    Step 'desktop probes (run_all.ps1 -Quick)' {
        # Prefer PowerShell 7 (pwsh) when available; Windows PowerShell 5.1 stays as a
        # fallback for machines that only have the inbox shell.
        $probeShell = (Get-Command pwsh -ErrorAction SilentlyContinue | Select-Object -First 1).Source
        if (-not $probeShell) { $probeShell = 'powershell' }
        & $probeShell -NoProfile -ExecutionPolicy Bypass -File tools\probe\run_all.ps1 -Quick
    }
}

Write-Host ''
if ($script:failed.Count -gt 0) {
    Write-Host ("FAILED: {0}" -f ($script:failed -join '; '))
    exit 1
}
Write-Host 'RESULT: PASS - all executed checks are green'
