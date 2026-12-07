using System;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading.Tasks;
using System.Windows;

namespace ModularShell.Standalone
{
    /// <summary>独立 64 位桌面宿主单入口：解析参数、配置未处理异常日志并启动主窗口。</summary>
    public static class App
    {
        private static readonly Regex QueryKeyPattern = new Regex(
            @"([?&]key=)[^&\s""']+",
            RegexOptions.IgnoreCase | RegexOptions.Compiled);

        [STAThread]
        public static int Main(string[] args)
        {
            var options = StartupOptions.Parse(args);

            AppDomain.CurrentDomain.UnhandledException += (sender, e) =>
            {
                WriteCrashLog(options.DataRoot, "AppDomain.UnhandledException", e.ExceptionObject as Exception ?? new Exception(Convert.ToString(e.ExceptionObject)));
            };

            TaskScheduler.UnobservedTaskException += (sender, e) =>
            {
                WriteCrashLog(options.DataRoot, "TaskScheduler.UnobservedTaskException", e.Exception);
                e.SetObserved();
            };

            try
            {
                var settings = StandaloneSettings.Load(options.DataRoot);
                string packageRoot = AppContext.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);
                bool startFullscreen = !options.Windowed && settings.StartFullscreen;

                var application = new Application { ShutdownMode = ShutdownMode.OnMainWindowClose };
                application.DispatcherUnhandledException += (sender, e) =>
                {
                    WriteCrashLog(options.DataRoot, "DispatcherUnhandledException", e.Exception);
                };

                var window = new StandaloneWindow(options, settings, packageRoot, startFullscreen);
                return application.Run(window);
            }
            catch (Exception ex)
            {
                WriteCrashLog(options.DataRoot, "Main", ex);
                return 1;
            }
        }

        /// <summary>追加未处理异常到 &lt;UserDataRoot&gt;/standalone/crash.log，日志写入失败不二次抛出。</summary>
        public static void WriteCrashLog(string dataRoot, string source, Exception exception)
        {
            try
            {
                string logDir = Path.Combine(dataRoot, "standalone");
                Directory.CreateDirectory(logDir);
                string logPath = Path.Combine(logDir, "crash.log");
                var sb = new StringBuilder();
                sb.Append('[').Append(DateTime.UtcNow.ToString("o")).Append("] ");
                sb.AppendLine(source ?? "Unknown");
                sb.AppendLine(exception != null ? exception.ToString() : "(null exception)");
                sb.AppendLine(new string('-', 60));
                string sanitized = QueryKeyPattern.Replace(sb.ToString(), "$1***");
                File.AppendAllText(logPath, sanitized, new UTF8Encoding(false));
            }
            catch
            {
            }
        }
    }
}
