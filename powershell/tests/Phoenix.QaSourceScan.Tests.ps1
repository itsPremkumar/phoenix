# Plain-assertion tests for the balanced delimiter scanner shared by QA gates.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'Phoenix.TestSupport.ps1')
. (Join-Path $root 'powershell/qa/lib/qa-source-scan.ps1')


$gatePath = Join-Path $root 'powershell/qa/gates/check-surrealql.ps1'
Assert-PhoenixEqual (Resolve-QaRoot -Root '' -ScriptPath $gatePath) $root 'QA root resolves from the calling gate path'

$braces = '{ let closing = "}"; { nested } } trailing'
Assert-PhoenixEqual (Get-BalancedSourceBlock $braces 0 '{' '}') '{ let closing = "}"; { nested } }' 'braces ignore quoted delimiters and keep nesting'

$parens = '(first, call(")"), (nested)) trailing'
Assert-PhoenixEqual (Get-BalancedSourceBlock $parens 0 '(' ')') '(first, call(")"), (nested))' 'parentheses ignore quoted delimiters and keep nesting'

Assert-PhoenixEqual (Get-BalancedSourceBlock '{ unclosed' 0 '{' '}') '' 'unclosed block returns empty text'

Assert-PhoenixEqual (Get-QaRelativePath -Root 'C:\phoenix' -FullPath 'c:\phoenix\crates\demo\src\lib.rs') 'crates/demo/src/lib.rs' 'QA source paths are root-relative and portable'
Assert-PhoenixEqual (Get-QaRelativePath -Root 'C:\phoenix' -FullPath 'C:/phoenix/crates/demo/src/lib.rs') 'crates/demo/src/lib.rs' 'QA source paths normalize mixed separators'
Assert-PhoenixEqual (Get-QaRelativePath -Root 'C:\phoenix' -FullPath '/outside/report.json' -TrimOutsideRoot) 'outside/report.json' 'QA outside-root labels can retain their trimmed legacy form'
$constants = @{ ROUTE = '/api/demo' }
Assert-PhoenixEqual (Resolve-QaArtifact '"/api/literal"' $constants) '/api/literal' 'quoted QA artifact resolves'
Assert-PhoenixEqual (Resolve-QaArtifact 'crate::ROUTE' $constants) '/api/demo' 'qualified QA constant resolves'
Assert-PhoenixEqual (Resolve-QaArtifact 'UNKNOWN' $constants) $null 'unresolved QA artifact remains null'

$manifestSource = @'
impl DemoPlugin {
    fn new() {
        PluginManifest::new("phoenix.demo", nested("argument, with commas"));
    }
}
'@
$pluginBody = 'impl PhoenixPlugin for DemoPlugin { async fn activate(&self) { register_service("demo"); } }'
$constantPattern = '(?m)(?:pub\s+)?const\s+(\w+)\s*:\s*&(?:\s*''static\s*)?str\s*=\s*"([^"]+)"'
Assert-PhoenixEqual (Get-QaPluginManifestId -SourceText $manifestSource -TypeName 'DemoPlugin' -PluginImplBody $pluginBody -Constants @{} -ConstantPattern $constantPattern) 'phoenix.demo' 'plugin manifest ID resolves from the inherent implementation'
Assert-PhoenixEqual (Get-QaPluginActivationBody -PluginImplBody $pluginBody) '{ register_service("demo"); }' 'plugin activation body uses the shared block scanner'
$pluginSource = [pscustomobject]@{ Rel = 'crates/demo/src/lib.rs'; Text = "$manifestSource`n$pluginBody" }
$plugins = @(Get-QaPluginImplementation -Sources @($pluginSource) `
    -ImplementationPattern (Get-QaPluginImplementationPattern) -ConstantPattern $constantPattern)
Assert-PhoenixEqual $plugins.Count 1 'plugin implementation discovery is shared'
Assert-PhoenixEqual $plugins[0].Id 'phoenix.demo' 'shared plugin discovery retains manifest ID'
$registrations = Get-QaPluginRegistration -ActivationBody `
    '{ register_required_route(ROUTE); register_service(SERVICE); register_tool(Arc::new(DemoTool)); register_health_check("status"); }' `
    -Constants @{ ROUTE = '/api/{}/demo'; SERVICE = 'demo-service' } -PluginId 'phoenix.demo' `
    -ToolNameByType @{ DemoTool = 'demo-tool' }
Assert-PhoenixEqual $registrations.Routes[0] '/api/phoenix.demo/demo' 'plugin routes use the shared registration parser'
Assert-PhoenixEqual $registrations.Services[0] 'demo-service' 'plugin services use the shared registration parser'
Assert-PhoenixEqual $registrations.Tools[0] 'demo-tool' 'plugin tools use the shared registration parser'
Assert-PhoenixEqual $registrations.ToolTypes[0] 'DemoTool' 'plugin tool types are preserved for reachability checks'
Assert-PhoenixEqual $registrations.Health[0] 'status' 'plugin health names use the shared registration parser'

$sourceRoot = Join-Path $env:TEMP ('phoenix-qa-source-test-' + [guid]::NewGuid().ToString('N'))
try {
    $sourcePath = Join-Path $sourceRoot 'crates/demo/src/lib.rs'
    $testPath = Join-Path $sourceRoot 'crates/demo/tests/test.rs'
    $null = New-Item -ItemType Directory -Force -Path (Split-Path -Parent $sourcePath), (Split-Path -Parent $testPath)
    Set-Content -LiteralPath $sourcePath -Value 'pub struct Demo;'
    Set-Content -LiteralPath $testPath -Value 'pub struct TestOnly;'
    $sources = @(Get-QaPluginRustSource -Root $sourceRoot)
    Assert-PhoenixEqual $sources.Count 1 'QA plugin sources exclude test directories'
    Assert-PhoenixEqual $sources[0].Rel 'crates/demo/src/lib.rs' 'QA plugin source paths are relative'
} finally {
    if (Test-Path -LiteralPath $sourceRoot) { Remove-Item -LiteralPath $sourceRoot -Recurse -Force }
}

Write-Host 'Phoenix.QaSourceScan tests passed'
