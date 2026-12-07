using System;
using System.IO;

namespace ModularShell.Standalone
{
    /// <summary>独立宿主启动参数：解析数据目录、窗口化启动与安全模式。</summary>
    public sealed class StartupOptions
    {
        public string DataRoot { get; set; }
        public bool Windowed { get; set; }
        public bool SafeMode { get; set; }

        public StartupOptions()
        {
            DataRoot = DefaultDataRoot();
        }

        /// <summary>默认返回 %LocalAppData%\ModularShell，跨平台回退到 LocalApplicationData\ModularShell。</summary>
        public static string DefaultDataRoot()
        {
            return DefaultDataRoot(Environment.GetEnvironmentVariable, Environment.GetFolderPath);
        }

        internal static string DefaultDataRoot(Func<string, string> getEnv, Func<Environment.SpecialFolder, string> getFolderPath)
        {
            string localAppData = getEnv != null ? getEnv("LOCALAPPDATA") : null;
            if (!string.IsNullOrWhiteSpace(localAppData))
                return Path.Combine(localAppData.Trim(), "ModularShell");

            string folder = getFolderPath != null ? getFolderPath(Environment.SpecialFolder.LocalApplicationData) : null;
            if (!string.IsNullOrWhiteSpace(folder))
                return Path.Combine(folder.Trim(), "ModularShell");

            string profile = getFolderPath != null ? getFolderPath(Environment.SpecialFolder.UserProfile) : null;
            if (!string.IsNullOrWhiteSpace(profile))
                return Path.Combine(profile.Trim(), ".local", "share", "ModularShell");

            return Path.Combine(AppContext.BaseDirectory, "ModularShellData");
        }

        /// <summary>解析命令行参数：支持 --data &lt;path&gt; / --data=&lt;path&gt;、--windowed、--safe。</summary>
        public static StartupOptions Parse(string[] args)
        {
            return Parse(args, DefaultDataRoot());
        }

        internal static StartupOptions Parse(string[] args, string defaultDataRoot)
        {
            var options = new StartupOptions { DataRoot = defaultDataRoot };
            if (args == null || args.Length == 0)
                return options;

            for (int i = 0; i < args.Length; i++)
            {
                string arg = args[i];
                if (string.IsNullOrWhiteSpace(arg))
                    continue;

                if (string.Equals(arg, "--windowed", StringComparison.OrdinalIgnoreCase))
                {
                    options.Windowed = true;
                }
                else if (string.Equals(arg, "--safe", StringComparison.OrdinalIgnoreCase))
                {
                    options.SafeMode = true;
                }
                else if (string.Equals(arg, "--data", StringComparison.OrdinalIgnoreCase))
                {
                    if (i + 1 < args.Length && !string.IsNullOrWhiteSpace(args[i + 1]) && !args[i + 1].StartsWith("--", StringComparison.Ordinal))
                    {
                        options.DataRoot = NormalizePath(args[++i], options.DataRoot);
                    }
                }
                else if (arg.StartsWith("--data=", StringComparison.OrdinalIgnoreCase))
                {
                    string raw = arg.Substring("--data=".Length);
                    if (!string.IsNullOrWhiteSpace(raw))
                    {
                        options.DataRoot = NormalizePath(raw, options.DataRoot);
                    }
                }
            }

            return options;
        }

        private static string NormalizePath(string raw, string fallback)
        {
            string trimmed = raw.Trim().Trim('"');
            if (string.IsNullOrWhiteSpace(trimmed))
                return fallback;
            try
            {
                return Path.GetFullPath(trimmed);
            }
            catch
            {
                return fallback;
            }
        }
    }
}
