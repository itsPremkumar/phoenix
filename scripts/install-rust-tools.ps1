# Compatibility shim - canonical home: powershell/build/install-rust-tools.ps1
& (Join-Path $PSScriptRoot '..\powershell\build\install-rust-tools.ps1') @args
exit $LASTEXITCODE
