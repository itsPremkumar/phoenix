# Applies every seed .surql file to the running Phoenix SurrealDB.
# Called by the database launcher; no application code knows about these files.
param(
  [string]$Endpoint = "ws://127.0.0.1:8000",
  [string]$Namespace = "phoenix",
  [string]$Database = "phoenix",
  [string]$User = "root",
  [string]$Cli = "C:\Users\PREM KUMAR\.surrealdb\components\db\4.0.1\surreal-db.exe",
  [string]$PassFile = "C:\Users\PREM KUMAR\AppData\Roaming\phoenix\store.pass"
)

$ErrorActionPreference = "Stop"
$pass = (Get-Content $PassFile -Raw).Trim()
$seedDir = Split-Path -Parent $MyInvocation.MyCommand.Path

Get-ChildItem -Path $seedDir -Filter "*.surql" -File | Sort-Object Name | ForEach-Object {
  Write-Host "Importing $($_.Name)"
  & $Cli import --endpoint $Endpoint --namespace $Namespace --database $Database --username $User --password $pass $_.FullName
  if ($LASTEXITCODE -ne 0) { throw "Failed to import $($_.Name)" }
}
