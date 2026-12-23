# Compila Drimitor con el toolchain GNU de Rust (no necesita Visual Studio).
# as.exe y dlltool.exe (de w64devkit) son las unicas piezas que rustup no trae completas.
$self = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained"
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:USERPROFILE\w64devkit\as-only;$self;$env:PATH"
# El .exe no debe llevar dentro las rutas de tu usuario.
$env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~"
Push-Location $PSScriptRoot
try {
    if ($args.Count) { & cargo @args; exit $LASTEXITCODE }
    & cargo build --release
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    & .\tools\harden.ps1 target\release\drimitor.exe
    # El instalador es el mismo programa con otro nombre.
    $v = (Get-Item target\release\drimitor.exe).VersionInfo.ProductVersion
    New-Item -ItemType Directory -Force dist | Out-Null
    Copy-Item target\release\drimitor.exe "dist\Drimitor-Setup-$v.exe" -Force
    "Instalador: dist\Drimitor-Setup-$v.exe"
} finally { Pop-Location }
