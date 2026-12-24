# Builds the installer, a zip without an installer, and their hashes into target\dist.
# Needs Rust, PowerShell 7 and Inno Setup 6. Publishes nothing.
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

    $packages = (cargo metadata --format-version 1 --locked | ConvertFrom-Json).packages
    $version = ($packages | Where-Object name -eq 'chum').version
    $windows = Split-Path ($packages | Where-Object name -eq 'windows').manifest_path

    # The licenses of everything that is inside the program.
    $folder = "$PSScriptRoot\target\release-build\Chum"
    Remove-Item $folder -Recurse -Force -ErrorAction Ignore
    New-Item -ItemType Directory "$folder\licenses", target\dist -Force | Out-Null
    Copy-Item LICENSE "$folder\licenses\Chum.txt"
    Copy-Item "$windows\license-mit" "$folder\licenses\windows-rs.txt"
    Copy-Item "$(rustc --print sysroot)\share\doc\rust\COPYRIGHT-library.html" "$folder\licenses\Rust.html"
    Copy-Item $file "$folder\Chum.exe"

    $inno = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" |
        Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $inno) { throw 'Install Inno Setup first: winget install JRSoftware.InnoSetup' }
    & $inno /Qp "/DVersion=$version" "/DProgram=$folder\Chum.exe" "/DLicenses=$folder\licenses" `
        "/DOut=$PSScriptRoot\target\dist" installer\chum.iss
    if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed.' }
    Compress-Archive $folder "target\dist\Chum-$version-portable.zip" -Force

    $names = "ChumSetup-$version.exe", "Chum-$version-portable.zip"
    $lines = $names | ForEach-Object { "$((Get-FileHash "target\dist\$_").Hash.ToLower())  $_" }
    $lines | Set-Content target\dist\SHA256.txt
    $lines
} finally {
    Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction Ignore
    Pop-Location
}
