# Builds the file for a release and its hash into target\dist. Publishes nothing.
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    if (git status --porcelain) { throw 'Commit or remove all changes first.' }
    pwsh -NoProfile -File check.ps1
    if ($LASTEXITCODE -ne 0) { throw 'The checks failed.' }

    # Rust writes the folders of the builder into the program. Shorten them, so that the
    # release does not carry the name of a user. This replaces the flags of .cargo\config.toml.
    $cargo = $env:CARGO_HOME ? $env:CARGO_HOME : "$HOME\.cargo"
    $flags = '-Ctarget-feature=+crt-static', "--remap-path-prefix=$(rustc --print sysroot)=rust",
        "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$PSScriptRoot=chum",
        '-Clink-arg=/PDBALTPATH:chum.pdb'
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
    cargo build --release --locked --target-dir target\release-build
    if ($LASTEXITCODE -ne 0) { throw 'The build failed.' }

    $file = 'target\release-build\release\chum.exe'
    $text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes("$PSScriptRoot\$file"))
    if ($text.Contains($env:USERNAME, 'OrdinalIgnoreCase')) { throw 'The program contains your user name.' }

    New-Item -ItemType Directory -Force target\dist | Out-Null
    Copy-Item $file target\dist\Chum.exe
    $hash = (Get-FileHash target\dist\Chum.exe).Hash.ToLower()
    "$hash  Chum.exe" | Set-Content target\dist\SHA256.txt
    "target\dist\Chum.exe  version $((Get-Item target\dist\Chum.exe).VersionInfo.ProductVersion)  $hash"
} finally {
    Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction Ignore
    Pop-Location
}
