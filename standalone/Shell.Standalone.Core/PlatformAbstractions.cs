using System.Collections.Generic;

namespace ModularShell.Standalone
{
    /// <summary>Windows 注册表当前用户分支读取抽象，便于跨平台测试。</summary>
    public interface IWindowsRegistry
    {
        string? GetCurrentUserString(string subKey, string valueName);
        int? GetCurrentUserInt(string subKey, string valueName);
    }

    /// <summary>运行中进程的最小快照信息。</summary>
    public sealed class ProcessEntry
    {
        public ProcessEntry()
        {
            Name = string.Empty;
        }

        public ProcessEntry(int id, string name, string? executablePath = null)
        {
            Id = id;
            Name = name ?? string.Empty;
            ExecutablePath = executablePath;
        }

        public int Id { get; init; }
        public string Name { get; init; }
        public string? ExecutablePath { get; init; }
    }

    /// <summary>系统活跃进程列表查询抽象。</summary>
    public interface IProcessInspector
    {
        IReadOnlyList<ProcessEntry> ListProcesses();
    }

    /// <summary>协议 URI 与本地可执行文件启动抽象。</summary>
    public interface IProcessLauncher
    {
        void LaunchUri(string uri);
        void LaunchExecutable(string executablePath, string? arguments = null, string? workingDirectory = null);
    }

    /// <summary>系统已安装应用包（AppX / MSIX）映射信息。</summary>
    public sealed class InstalledAppInfo
    {
        public InstalledAppInfo()
        {
            PackageFamilyName = string.Empty;
            InstallLocation = string.Empty;
        }

        public InstalledAppInfo(string packageFamilyName, string installLocation, string? displayName = null)
        {
            PackageFamilyName = packageFamilyName ?? string.Empty;
            InstallLocation = installLocation ?? string.Empty;
            DisplayName = displayName;
        }

        public string PackageFamilyName { get; init; }
        public string InstallLocation { get; init; }
        public string? DisplayName { get; init; }
    }

    /// <summary>已安装系统应用包查询抽象。</summary>
    public interface IInstalledAppsInspector
    {
        IReadOnlyList<InstalledAppInfo> ListInstalledApps();
    }
}
