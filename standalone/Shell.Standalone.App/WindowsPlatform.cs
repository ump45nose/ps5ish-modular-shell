using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using Microsoft.Win32;

namespace ModularShell.Standalone
{
    /// <summary>Windows 平台具体实现：注册表查询、活跃进程枚举、协议与可执行启动、AppX/Xbox 应用探测。</summary>
    public sealed class WindowsPlatform : IWindowsRegistry, IProcessInspector, IProcessLauncher, IInstalledAppsInspector
    {
        private const string AppModelPackagesRegistryPath =
            @"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

        public string GetCurrentUserString(string subKey, string valueName)
        {
            if (string.IsNullOrWhiteSpace(subKey) || string.IsNullOrWhiteSpace(valueName))
                return null;

            try
            {
                using (var key = Registry.CurrentUser.OpenSubKey(subKey, writable: false))
                {
                    if (key == null)
                        return null;
                    object value = key.GetValue(valueName);
                    return value != null ? Convert.ToString(value, CultureInfo.InvariantCulture) : null;
                }
            }
            catch
            {
                return null;
            }
        }

        public int? GetCurrentUserInt(string subKey, string valueName)
        {
            if (string.IsNullOrWhiteSpace(subKey) || string.IsNullOrWhiteSpace(valueName))
                return null;

            try
            {
                using (var key = Registry.CurrentUser.OpenSubKey(subKey, writable: false))
                {
                    if (key == null)
                        return null;
                    object value = key.GetValue(valueName);
                    if (value == null)
                        return null;
                    if (value is int intValue)
                        return intValue;
                    if (value is long longValue && longValue >= int.MinValue && longValue <= int.MaxValue)
                        return (int)longValue;
                    if (int.TryParse(Convert.ToString(value, CultureInfo.InvariantCulture), NumberStyles.Integer, CultureInfo.InvariantCulture, out int parsed))
                        return parsed;
                    return null;
                }
            }
            catch
            {
                return null;
            }
        }

        public IReadOnlyList<ProcessEntry> ListProcesses()
        {
            Process[] processes;
            try
            {
                processes = Process.GetProcesses();
            }
            catch
            {
                return Array.Empty<ProcessEntry>();
            }

            var results = new List<ProcessEntry>(processes.Length);
            foreach (var process in processes)
            {
                try
                {
                    int pid = process.Id;
                    string name = string.Empty;
                    try { name = process.ProcessName ?? string.Empty; } catch { }

                    string executablePath = null;
                    try { executablePath = process.MainModule != null ? process.MainModule.FileName : null; } catch { }

                    results.Add(new ProcessEntry(pid, name, executablePath));
                }
                catch
                {
                }
                finally
                {
                    try { process.Dispose(); } catch { }
                }
            }

            return results;
        }

        public void LaunchUri(string uri)
        {
            if (string.IsNullOrWhiteSpace(uri))
                throw new ArgumentException("启动协议 URI 不能为空。", nameof(uri));

            Process.Start(new ProcessStartInfo(uri)
            {
                UseShellExecute = true
            });
        }

        public void LaunchExecutable(string executablePath, string arguments = null, string workingDirectory = null)
        {
            if (string.IsNullOrWhiteSpace(executablePath))
                throw new ArgumentException("可执行文件路径不能为空。", nameof(executablePath));

            var startInfo = new ProcessStartInfo(executablePath)
            {
                Arguments = arguments ?? string.Empty,
                UseShellExecute = true
            };

            if (!string.IsNullOrWhiteSpace(workingDirectory) && Directory.Exists(workingDirectory))
                startInfo.WorkingDirectory = workingDirectory;

            Process.Start(startInfo);
        }

        public IReadOnlyList<InstalledAppInfo> ListInstalledApps()
        {
            var results = new List<InstalledAppInfo>();
            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

            TryCollectFromAppModelRegistry(results, seen);

            return results;
        }

        private static void TryCollectFromAppModelRegistry(List<InstalledAppInfo> results, HashSet<string> seen)
        {
            try
            {
                using (var root = Registry.CurrentUser.OpenSubKey(AppModelPackagesRegistryPath, writable: false))
                {
                    if (root == null)
                        return;

                    foreach (string packageFullName in root.GetSubKeyNames())
                    {
                        if (string.IsNullOrWhiteSpace(packageFullName))
                            continue;

                        string packageFamilyName = DerivePackageFamilyName(packageFullName);
                        if (string.IsNullOrWhiteSpace(packageFamilyName))
                            continue;

                        try
                        {
                            using (var pkgKey = root.OpenSubKey(packageFullName, writable: false))
                            {
                                if (pkgKey == null)
                                    continue;

                                string installLocation = pkgKey.GetValue("PackageRootFolder") as string;
                                if (string.IsNullOrWhiteSpace(installLocation))
                                    continue;

                                string displayName = pkgKey.GetValue("DisplayName") as string;
                                string dedupKey = packageFamilyName + "|" + installLocation.Trim();
                                if (seen.Add(dedupKey))
                                    results.Add(new InstalledAppInfo(packageFamilyName, installLocation.Trim(), displayName));
                            }
                        }
                        catch
                        {
                        }
                    }
                }
            }
            catch
            {
            }
        }

        /// <summary>从 PackageFullName（Name_Version_Arch_ResourceId_PublisherId）提取 PackageFamilyName（Name_PublisherId）。</summary>
        private static string DerivePackageFamilyName(string packageFullName)
        {
            string trimmed = packageFullName.Trim();
            int firstUnderscore = trimmed.IndexOf('_');
            int lastUnderscore = trimmed.LastIndexOf('_');
            if (firstUnderscore <= 0 || lastUnderscore <= firstUnderscore || lastUnderscore >= trimmed.Length - 1)
                return null;

            string name = trimmed.Substring(0, firstUnderscore);
            string publisherId = trimmed.Substring(lastUnderscore + 1);
            return name + "_" + publisherId;
        }
    }
}
