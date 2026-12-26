param(
    [Parameter(Mandatory = $false)]
    [ValidateRange(1, 5)]
    [int]$Samples = 3
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Config.ps1')
Add-Type -AssemblyName System.Net.Http
Add-Type -AssemblyName System.Windows.Forms

Add-Type -TypeDefinition @'
using System;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading;

public sealed class PhoenixTrayHealthFixture : IDisposable
{
    private readonly TcpListener listener;
    private readonly Thread worker;
    private int statusCode = 503;
    private int requests;

    public int Port { get; private set; }
    public int RequestCount { get { return Interlocked.CompareExchange(ref requests, 0, 0); } }

    public PhoenixTrayHealthFixture()
    {
        listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        Port = ((IPEndPoint)listener.LocalEndpoint).Port;
        worker = new Thread(Serve) { IsBackground = true, Name = "Phoenix tray health fixture" };
        worker.Start();
    }

    public void SetStatus(int value)
    {
        Interlocked.Exchange(ref statusCode, value);
    }

    private void Serve()
    {
        while (true)
        {
            TcpClient client;
            try
            {
                client = listener.AcceptTcpClient();
            }
            catch (SocketException)
            {
                return;
            }
            catch (ObjectDisposedException)
            {
                return;
            }

            using (client)
            using (NetworkStream stream = client.GetStream())
            using (StreamReader reader = new StreamReader(stream, Encoding.ASCII, false, 1024, true))
            {
                string line;
                while ((line = reader.ReadLine()) != null && line.Length != 0) { }

                Interlocked.Increment(ref requests);
                int responseStatus = Interlocked.CompareExchange(ref statusCode, 0, 0);
                string bodyText = responseStatus == 200
                    ? "{\"version\":\"fixture\"}"
                    : "{\"error\":\"starting\"}";
                byte[] body = Encoding.UTF8.GetBytes(bodyText);
                string reason = responseStatus == 200 ? "OK" : "Service Unavailable";
                string headerText = String.Format(
                    "HTTP/1.1 {0} {1}\r\nContent-Type: application/json\r\nContent-Length: {2}\r\nConnection: close\r\n\r\n",
                    responseStatus,
                    reason,
                    body.Length);
                byte[] header = Encoding.ASCII.GetBytes(headerText);
                stream.Write(header, 0, header.Length);
                stream.Write(body, 0, body.Length);
                stream.Flush();
            }
        }
    }

    public void Dispose()
    {
        listener.Stop();
        if (!worker.Join(TimeSpan.FromSeconds(2)))
        {
            throw new TimeoutException("The loopback tray health fixture did not stop.");
        }
    }
}
'@

$trayScript = Join-Path (Split-Path -Parent $PSScriptRoot) 'runtime/tray.ps1'
$tokens = $null
$parseErrors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile($trayScript, [ref]$tokens, [ref]$parseErrors)
if ($parseErrors -and $parseErrors.Count -gt 0) {
    throw "The tray script has parse errors: $($parseErrors[0].Message)"
}
$healthFunction = $ast.Find({
    param($node)
    $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
    $node.Name -eq 'Test-PhoenixHealth'
}, $true)
if (-not $healthFunction) { throw 'Test-PhoenixHealth was not found in the tray script.' }
$openFunction = $ast.Find({
    param($node)
    $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
    $node.Name -eq 'Open-PhoenixUi'
}, $true)
if (-not $openFunction) { throw 'Open-PhoenixUi was not found in the tray script.' }

$fixture = [PhoenixTrayHealthFixture]::new()
$handler = [System.Net.Http.HttpClientHandler]::new()
$handler.UseProxy = $false
$script:httpClient = [System.Net.Http.HttpClient]::new($handler)
$script:httpClient.Timeout = [TimeSpan]::FromSeconds(2)
$script:Port = $fixture.Port
$script:TrayHost = $script:PhoenixHost
$script:healthTask = $null
$script:nextProbe = [DateTime]::MinValue
. ([scriptblock]::Create($healthFunction.Extent.Text))

try {
    $measurements = @()
    for ($sample = 1; $sample -le $Samples; $sample++) {
        $fixture.SetStatus(503)
        $script:healthTask = $null
        $script:nextProbe = [DateTime]::MinValue

        $unready = $null
        $initialDeadline = [DateTime]::UtcNow.AddSeconds(5)
        while ($null -eq $unready -and [DateTime]::UtcNow -lt $initialDeadline) {
            $unready = Test-PhoenixHealth
            if ($null -eq $unready) { Start-Sleep -Milliseconds 25 }
        }
        if ($null -eq $unready) { throw "Sample $sample did not receive the fixture's 503 response." }
        if ($unready.Up) { throw "Sample $sample expected an unready response before the transition." }

        $fixture.SetStatus(200)
        $clock = [System.Diagnostics.Stopwatch]::StartNew()
        $ready = $null
        $readyDeadline = [DateTime]::UtcNow.AddSeconds(20)
        while ($null -eq $ready -and [DateTime]::UtcNow -lt $readyDeadline) {
            $ready = Test-PhoenixHealth
            if ($null -eq $ready) { Start-Sleep -Milliseconds 1000 }
        }
        $clock.Stop()
        if ($null -eq $ready) { throw "Sample $sample did not observe the fixture's 200 response." }
        if (-not $ready.Up) { throw "Sample $sample reported the ready response as unhealthy." }

        $measurements += [pscustomobject]@{
            Sample = $sample
            ReadyDetectionMs = $clock.Elapsed.TotalMilliseconds
            Requests = $fixture.RequestCount
        }
    }

    $sorted = @($measurements | Sort-Object ReadyDetectionMs)
    $median = $sorted[[int][Math]::Floor(($sorted.Count - 1) / 2)].ReadyDetectionMs
    $minimum = ($measurements | Measure-Object -Property ReadyDetectionMs -Minimum).Minimum
    $maximum = ($measurements | Measure-Object -Property ReadyDetectionMs -Maximum).Maximum
    $measurements | Format-Table -AutoSize
    Write-Output ("samples={0} median_ms={1:N0} min_ms={2:N0} max_ms={3:N0} fixture=loopback-503-to-200 timer_tick_ms=1000" -f $Samples, $median, $minimum, $maximum)

    $script:Exe = 'phoenix.exe'
    $script:WorkingDir = '.'
    $script:UiUrl = Get-PhoenixUrl
    $script:healthy = $true
    $script:EnsureFrontend = $false
    $script:lastOpenRequestTicks = 0
    $script:openLaunches = @()
    function Start-Process {
        param(
            [string]$FilePath,
            [object[]]$ArgumentList,
            [string]$WorkingDirectory,
            [string]$WindowStyle
        )
        $script:openLaunches += [pscustomobject]@{
            FilePath = $FilePath
            ArgumentList = @($ArgumentList)
            WorkingDirectory = $WorkingDirectory
        }
    }
    . ([scriptblock]::Create($openFunction.Extent.Text))

    Open-PhoenixUi
    Open-PhoenixUi
    if ($script:openLaunches.Count -ne 1 -or $script:openLaunches[0].FilePath -ne $script:UiUrl) {
        throw 'A ready-server gesture must open its URL directly exactly once.'
    }

    $script:lastOpenRequestTicks = 0
    $script:EnsureFrontend = $true
    Open-PhoenixUi
    if ($script:openLaunches.Count -ne 2 -or
        $script:openLaunches[1].FilePath -ne $script:Exe -or
        ($script:openLaunches[1].ArgumentList -join ' ') -ne 'tray --open') {
        throw 'A frontend that needs preparation must retain the CLI open path.'
    }

    $script:lastOpenRequestTicks = 0
    $script:EnsureFrontend = $false
    $script:healthy = $false
    Open-PhoenixUi
    if ($script:openLaunches.Count -ne 3 -or
        $script:openLaunches[2].FilePath -ne $script:Exe -or
        ($script:openLaunches[2].ArgumentList -join ' ') -ne 'tray --open') {
        throw 'An unready server must retain the CLI open path.'
    }

    $script:lastOpenRequestTicks = 0
    $script:healthy = $true
    $script:UiUrl = ''
    Open-PhoenixUi
    if ($script:openLaunches.Count -ne 4 -or
        $script:openLaunches[3].FilePath -ne $script:Exe -or
        ($script:openLaunches[3].ArgumentList -join ' ') -ne 'tray --open') {
        throw 'A tray host without a resolved UI URL must retain the CLI open path.'
    }
    Write-Output 'open_behavior=ready-direct:1,double-click-coalesced:1,frontend-preparation-fallback:1,unready-fallback:1,missing-url-fallback:1'
}
finally {
    $script:httpClient.Dispose()
    $fixture.Dispose()
}
