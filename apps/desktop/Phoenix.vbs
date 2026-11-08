' Phoenix AI Agent - Silent Windows Launcher
Set WshShell = CreateObject("WScript.Shell")
appData = WshShell.ExpandEnvironmentStrings("%APPDATA%")
psScript = appData & "\phoenix\bin\launch-phoenix.ps1"
command = "C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File """ & psScript & """"
WshShell.Run command, 0, False
Set WshShell = Nothing
