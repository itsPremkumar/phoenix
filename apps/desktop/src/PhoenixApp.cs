using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

namespace Phoenix.Desktop
{
    static class Program
    {
        private const string AppTitle = "Phoenix AI Agent";
        private const string MutexName = "Local\\PhoenixDesktopApplicationMutex";
        private const string RunRegistryKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
        private const string RunRegistryValue = "PhoenixDesktop";
        private const int DefaultPort = 8181;
        private const int DevPort = 3000;

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool SetForegroundWindow(IntPtr hWnd);

        [DllImport("user32.dll", EntryPoint = "FindWindow", SetLastError = true)]
        private static extern IntPtr FindWindowByCaption(IntPtr ZeroOnly, string lpWindowName);

        [DllImport("user32.dll")]
        private static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
        private const int SW_RESTORE = 9;

        private static Mutex appMutex;
        private static NotifyIcon trayIcon;
        private static ContextMenuStrip trayMenu;
        private static ToolStripMenuItem statusMenuItem;
        private static ToolStripMenuItem startupMenuItem;
        private static System.Windows.Forms.Timer healthTimer;
        private static Process browserProcess;
        private static string phoenixExePath;
        private static string appDataDir;
        private static string logsDir;

        private static void Log(string message)
        {
            try
            {
                string logFile = Path.Combine(logsDir ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "phoenix", "logs"), "desktop.log");
                File.AppendAllText(logFile, string.Format("[{0:yyyy-MM-dd HH:mm:ss}] {1}\r\n", DateTime.Now, message));
            }
            catch { }
        }

        [STAThread]
        static void Main(string[] args)
        {
            InitializePaths();
            Log("PhoenixApp starting. Args: " + string.Join(" ", args));

            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);

            bool isNewInstance;
            appMutex = new Mutex(true, MutexName, out isNewInstance);
            if (!isNewInstance)
            {
                Log("Another instance already running. Activating existing window.");
                ActivateExistingWindow();
                return;
            }

            Log("Single instance acquired. Initializing components...");
            try
            {
                EnsureEngineRunning();
                Log("Engine checked.");
                SetupTray();
                Log("Tray setup.");
                LaunchAppWindow();
                Log("App window launched. Entering message loop.");
                Application.Run();
            }
            catch (Exception ex)
            {
                Log("Fatal exception: " + ex);
            }
        }

        private static void InitializePaths()
        {
            appDataDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "phoenix");
            logsDir = Path.Combine(appDataDir, "logs");
            Directory.CreateDirectory(appDataDir);
            Directory.CreateDirectory(logsDir);

            phoenixExePath = ResolvePhoenixExecutable();
            Log("Selected Phoenix executable: " + phoenixExePath);
        }

        private static string ResolvePhoenixExecutable()
        {
            string configuredPath = Environment.GetEnvironmentVariable("PHOENIX_BIN");
            if (!string.IsNullOrWhiteSpace(configuredPath))
            {
                string expandedPath = Environment.ExpandEnvironmentVariables(configuredPath.Trim().Trim('"'));
                if (File.Exists(expandedPath))
                    return Path.GetFullPath(expandedPath);
                Log("PHOENIX_BIN does not exist: " + expandedPath);
            }

            // The release installer updates LocalAppData; the service installer
            // may also maintain a newer machine-wide copy in ProgramData. Keep
            // the old AppData path as a compatibility fallback, but select the
            // newest installed copy so an abandoned binary cannot shadow an update.
            var installedCandidates = new System.Collections.Generic.List<string>();
            string localData = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            string commonData = Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData);
            if (!string.IsNullOrWhiteSpace(localData))
                installedCandidates.Add(Path.Combine(localData, "phoenix", "bin", "phoenix.exe"));
            if (!string.IsNullOrWhiteSpace(commonData))
                installedCandidates.Add(Path.Combine(commonData, "phoenix", "bin", "phoenix.exe"));
            installedCandidates.Add(Path.Combine(appDataDir, "bin", "phoenix.exe"));

            string pathValue = Environment.GetEnvironmentVariable("PATH") ?? string.Empty;
            foreach (string directory in pathValue.Split(Path.PathSeparator))
            {
                if (!string.IsNullOrWhiteSpace(directory))
                    installedCandidates.Add(Path.Combine(directory.Trim().Trim('"'), "phoenix.exe"));
            }

            string newestPath = FindNewestPhoenixExecutable(installedCandidates);
            if (newestPath != null) return newestPath;

            // Development targets are a fallback only; a recently compiled
            // debug binary must never shadow an installed release by timestamp.
            var developmentCandidates = new System.Collections.Generic.List<string>();
            string workspaceRoot = Environment.GetEnvironmentVariable("PHOENIX_WORKSPACE") ?? Environment.CurrentDirectory;
            developmentCandidates.Add(Path.Combine(workspaceRoot, "target", "debug", "phoenix.exe"));
            developmentCandidates.Add(Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "target", "debug", "phoenix.exe"));
            return FindNewestPhoenixExecutable(developmentCandidates) ?? "phoenix.exe";
        }

        private static string FindNewestPhoenixExecutable(System.Collections.Generic.IEnumerable<string> candidates)
        {
            string newestPath = null;
            DateTime newestWrite = DateTime.MinValue;
            foreach (string candidate in candidates)
            {
                try
                {
                    if (!File.Exists(candidate)) continue;
                    DateTime lastWrite = File.GetLastWriteTimeUtc(candidate);
                    if (newestPath == null || lastWrite > newestWrite)
                    {
                        newestPath = Path.GetFullPath(candidate);
                        newestWrite = lastWrite;
                    }
                }
                catch (Exception ex)
                {
                    Log("Could not inspect Phoenix executable candidate '" + candidate + "': " + ex.Message);
                }
            }

            return newestPath;
        }

        private static bool IsPortOpen(int port)
        {
            try
            {
                using (var client = new TcpClient())
                {
                    var result = client.BeginConnect("127.0.0.1", port, null, null);
                    bool success = result.AsyncWaitHandle.WaitOne(500);
                    if (!success) return false;
                    client.EndConnect(result);
                    return true;
                }
            }
            catch
            {
                return false;
            }
        }

        private static void EnsureEngineRunning()
        {
            if (IsPortOpen(DefaultPort))
            {
                return;
            }

            // Start backend daemon detached
            if (File.Exists(phoenixExePath))
            {
                try
                {
                    var psi = new ProcessStartInfo
                    {
                        FileName = phoenixExePath,
                        Arguments = "serve",
                        WorkingDirectory = Path.GetDirectoryName(phoenixExePath),
                        CreateNoWindow = true,
                        UseShellExecute = false,
                        WindowStyle = ProcessWindowStyle.Hidden
                    };
                    Process.Start(psi);

                    // Wait up to 15 seconds for backend to respond
                    for (int i = 0; i < 30; i++)
                    {
                        Thread.Sleep(500);
                        if (IsPortOpen(DefaultPort))
                            break;
                    }
                }
                catch
                {
                    // Ignore, fallback to launching UI
                }
            }
        }

        private static string GetTargetUrl()
        {
            if (IsPortOpen(DevPort))
            {
                return "http://127.0.0.1:" + DevPort;
            }
            return "http://127.0.0.1:" + DefaultPort;
        }

        private static void LaunchAppWindow()
        {
            string url = GetTargetUrl();
            string profileDir = Path.Combine(appDataDir, "desktop-profile");
            Directory.CreateDirectory(profileDir);

            string edgePath = @"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
            string chromePath = @"C:\Program Files\Google\Chrome\Application\chrome.exe";
            string browserExe = null;

            if (File.Exists(edgePath))
                browserExe = edgePath;
            else if (File.Exists(chromePath))
                browserExe = chromePath;

            if (browserExe != null)
            {
                string arguments = string.Format("--app=\"{0}\" --window-size=1400,900 --user-data-dir=\"{1}\" --enable-features=OverlayScrollbar", url, profileDir);
                try
                {
                    var psi = new ProcessStartInfo
                    {
                        FileName = browserExe,
                        Arguments = arguments,
                        UseShellExecute = false
                    };
                    browserProcess = Process.Start(psi);
                }
                catch
                {
                    Process.Start(new ProcessStartInfo(url) { UseShellExecute = true });
                }
            }
            else
            {
                Process.Start(new ProcessStartInfo(url) { UseShellExecute = true });
            }
        }

        private static void ActivateExistingWindow()
        {
            // Look for Phoenix window
            IntPtr hWnd = FindWindowByCaption(IntPtr.Zero, "Phoenix");
            if (hWnd == IntPtr.Zero)
            {
                hWnd = FindWindowByCaption(IntPtr.Zero, AppTitle);
            }

            if (hWnd != IntPtr.Zero)
            {
                ShowWindow(hWnd, SW_RESTORE);
                SetForegroundWindow(hWnd);
            }
            else
            {
                // Relaunch the UI window
                string url = (IsPortOpen(DevPort)) ? "http://127.0.0.1:3000" : "http://127.0.0.1:8181";
                string profileDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "phoenix", "desktop-profile");
                string edgePath = @"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
                if (File.Exists(edgePath))
                {
                    Process.Start(new ProcessStartInfo
                    {
                        FileName = edgePath,
                        Arguments = string.Format("--app=\"{0}\" --window-size=1400,900 --user-data-dir=\"{1}\"", url, profileDir)
                    });
                }
                else
                {
                    Process.Start(new ProcessStartInfo(url) { UseShellExecute = true });
                }
            }
        }

        private static void SetupTray()
        {
            trayMenu = new ContextMenuStrip();
            trayMenu.ShowImageMargin = false;

            var openItem = new ToolStripMenuItem("Open Phoenix", null, (s, e) => {
                ActivateExistingWindow();
            });
            openItem.Font = new Font(openItem.Font, FontStyle.Bold);
            trayMenu.Items.Add(openItem);

            var newChatItem = new ToolStripMenuItem("New Thread", null, (s, e) => {
                ActivateExistingWindow();
            });
            trayMenu.Items.Add(newChatItem);

            trayMenu.Items.Add(new ToolStripSeparator());

            statusMenuItem = new ToolStripMenuItem("Status: checking...");
            statusMenuItem.Enabled = false;
            trayMenu.Items.Add(statusMenuItem);

            var restartItem = new ToolStripMenuItem("Restart Server", null, (s, e) => {
                RestartEngine();
            });
            trayMenu.Items.Add(restartItem);

            trayMenu.Items.Add(new ToolStripSeparator());

            startupMenuItem = new ToolStripMenuItem("Run at Windows Startup", null, (s, e) => {
                ToggleStartup();
            });
            startupMenuItem.Checked = IsStartupEnabled();
            trayMenu.Items.Add(startupMenuItem);

            var openLogsItem = new ToolStripMenuItem("Open Logs Folder", null, (s, e) => {
                if (Directory.Exists(logsDir)) Process.Start("explorer.exe", logsDir);
            });
            trayMenu.Items.Add(openLogsItem);

            trayMenu.Items.Add(new ToolStripSeparator());

            var quitItem = new ToolStripMenuItem("Quit Phoenix", null, (s, e) => {
                ShutdownApp();
            });
            trayMenu.Items.Add(quitItem);

            trayIcon = new NotifyIcon();
            trayIcon.Text = "Phoenix AI Agent";
            trayIcon.ContextMenuStrip = trayMenu;
            trayIcon.Visible = true;

            // Generate Icon
            trayIcon.Icon = CreateFlameIcon(true);

            trayIcon.DoubleClick += (s, e) => {
                ActivateExistingWindow();
            };

            // Health polling timer
            healthTimer = new System.Windows.Forms.Timer();
            healthTimer.Interval = 2000;
            healthTimer.Tick += (s, e) => CheckHealth();
            healthTimer.Start();
            CheckHealth();
        }

        private static Icon CreateFlameIcon(bool active)
        {
            try
            {
                string iconPath = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, @"apps\frontend\src-tauri\icons\icon.ico");
                if (File.Exists(iconPath))
                {
                    return new Icon(iconPath, 32, 32);
                }
            }
            catch { }

            // Dynamic vector flame icon
            using (var bmp = new Bitmap(32, 32))
            using (var g = Graphics.FromImage(bmp))
            {
                g.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;
                g.Clear(Color.Transparent);

                using (var bgBrush = new SolidBrush(Color.FromArgb(24, 24, 27)))
                {
                    g.FillEllipse(bgBrush, 1, 1, 30, 30);
                }

                Color bodyColor = active ? Color.FromArgb(249, 115, 22) : Color.FromArgb(120, 120, 128);
                Color coreColor = active ? Color.FromArgb(253, 224, 71) : Color.FromArgb(160, 160, 168);

                using (var bodyBrush = new SolidBrush(bodyColor))
                using (var coreBrush = new SolidBrush(coreColor))
                {
                    Point[] bodyPoints = new Point[] {
                        new Point(16, 4), new Point(24, 14), new Point(22, 24),
                        new Point(16, 28), new Point(10, 24), new Point(8, 14)
                    };
                    g.FillPolygon(bodyBrush, bodyPoints);

                    Point[] corePoints = new Point[] {
                        new Point(16, 12), new Point(20, 18), new Point(18, 24),
                        new Point(16, 26), new Point(14, 24), new Point(12, 18)
                    };
                    g.FillPolygon(coreBrush, corePoints);
                }

                IntPtr hIcon = bmp.GetHicon();
                return Icon.FromHandle(hIcon);
            }
        }

        private static async void CheckHealth()
        {
            bool up = IsPortOpen(DefaultPort);
            if (up)
            {
                statusMenuItem.Text = "Status: Online (0.1.0)";
                trayIcon.Text = "Phoenix AI Agent - Online";
            }
            else
            {
                statusMenuItem.Text = "Status: Backend offline";
                trayIcon.Text = "Phoenix AI Agent - Offline";
            }
        }

        private static void RestartEngine()
        {
            try
            {
                foreach (var p in Process.GetProcessesByName("phoenix"))
                {
                    try { p.Kill(); } catch { }
                }
                Thread.Sleep(1000);
                EnsureEngineRunning();
            }
            catch { }
        }

        private static bool IsStartupEnabled()
        {
            try
            {
                using (var key = Registry.CurrentUser.OpenSubKey(RunRegistryKey, false))
                {
                    return key != null && key.GetValue(RunRegistryValue) != null;
                }
            }
            catch { return false; }
        }

        private static void ToggleStartup()
        {
            try
            {
                using (var key = Registry.CurrentUser.OpenSubKey(RunRegistryKey, true))
                {
                    if (key == null) return;
                    bool current = key.GetValue(RunRegistryValue) != null;
                    if (current)
                    {
                        key.DeleteValue(RunRegistryValue, false);
                        startupMenuItem.Checked = false;
                    }
                    else
                    {
                        string exe = Application.ExecutablePath;
                        key.SetValue(RunRegistryValue, "\"" + exe + "\"");
                        startupMenuItem.Checked = true;
                    }
                }
            }
            catch { }
        }

        private static void ShutdownApp()
        {
            try
            {
                if (healthTimer != null) healthTimer.Stop();
                if (trayIcon != null)
                {
                    trayIcon.Visible = false;
                    trayIcon.Dispose();
                }
                if (appMutex != null)
                {
                    appMutex.ReleaseMutex();
                    appMutex.Dispose();
                }
            }
            catch { }
            Application.Exit();
        }
    }
}
