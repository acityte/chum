# Format, lint and tests. Exits with an error at the first step that fails.
$steps = @(
    @('fmt', '--check'),
    @('clippy', '--all-targets', '--', '-D', 'warnings'),
    @('test')
)
Push-Location $PSScriptRoot
try {
    foreach ($step in $steps) {
        cargo @step
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
} finally {
    Pop-Location
}
