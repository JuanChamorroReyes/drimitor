# Compila drimitor con el toolchain GNU de Rust (no necesita Visual Studio).
# as.exe y dlltool.exe (de w64devkit) son las unicas piezas que rustup no trae completas.
$self = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained"
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:USERPROFILE\w64devkit\as-only;$self;$env:PATH"
Push-Location $PSScriptRoot
try { if ($args.Count) { & cargo @args } else { & cargo build --release } } finally { Pop-Location }
exit $LASTEXITCODE
