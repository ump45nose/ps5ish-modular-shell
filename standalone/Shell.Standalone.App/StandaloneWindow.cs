using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using ModularShell.PlayniteIntegration;

namespace ModularShell.Standalone
{
    /// <summary>独立全屏桌面主窗口：支持无边框全屏、F11 窗口切换与快捷面板联动。</summary>
    public sealed class StandaloneWindow : Window
    {
        private const double WindowedWidth = 1280;
        private const double WindowedHeight = 760;

        private readonly StartupOptions options;
        private readonly StandaloneSettings settings;
        private readonly string packageRoot;
        private readonly IGameSource gameSource;
        private readonly StandaloneGameSource ownedGameSource;
        private readonly SteamTrophyService ownedTrophyService;
        private readonly CancellationTokenSource lifetimeCts = new CancellationTokenSource();
        private readonly ShellControl shellControl;
        private readonly SdlGamepadHost gamepadHost;
        private readonly QuickPanelBridge quickPanel = new QuickPanelBridge();
        private IGameSessionEvents sessionEvents;
        private bool isFullscreen;
        private bool sessionBusy;
        private GameItem lastSelectedItem;
        private volatile bool closed;

        public ShellControl Shell { get { return shellControl; } }
        public StandaloneSettings Settings { get { return settings; } }

        public StandaloneWindow(
            StartupOptions options,
            StandaloneSettings settings,
            string packageRoot,
            bool startFullscreen,
            IGameSource gameSource = null,
            ITrophyDataProvider trophyProvider = null)
        {
            this.options = options ?? new StartupOptions();
            this.settings = settings ?? new StandaloneSettings();
            this.packageRoot = packageRoot ?? AppContext.BaseDirectory;

            if (gameSource != null)
            {
                this.gameSource = gameSource;
            }
            else
            {
                ownedGameSource = CreateDefaultGameSource(this.options, this.settings);
                this.gameSource = ownedGameSource;
            }

            Title = "Modular Shell";
            MinWidth = 800;
            MinHeight = 500;
            WindowStartupLocation = WindowStartupLocation.CenterScreen;
            Background = new SolidColorBrush(Color.FromRgb(8, 16, 29));

            shellControl = new ShellControl(this.gameSource, this.packageRoot, this.options.DataRoot, this.options.SafeMode);
            if (trophyProvider != null)
            {
                shellControl.SetTrophyProvider(trophyProvider);
            }
            else
            {
                ownedTrophyService = new SteamTrophyService(
                    () => (this.settings.SteamApiKey, this.settings.SteamId64),
                    this.options.DataRoot);
                shellControl.SetTrophyProvider(ownedTrophyService);
            }
            Content = shellControl;

            gamepadHost = new SdlGamepadHost(shellControl, this.settings, this.packageRoot);
            shellControl.SelectionChanged += OnSelectionChanged;

            sessionEvents = this.gameSource as IGameSessionEvents;
            if (sessionEvents != null)
                sessionEvents.SessionChanged += OnSessionChanged;

            ContextMenu = BuildHostMenu();
            ApplyDisplayMode(startFullscreen);

            Loaded += OnWindowLoaded;
            Activated += OnWindowActivated;
            Deactivated += OnWindowDeactivated;
            PreviewKeyDown += OnPreviewKeyDown;
            Closed += OnWindowClosed;
        }

        private static StandaloneGameSource CreateDefaultGameSource(StartupOptions options, StandaloneSettings settings)
        {
            var platform = new WindowsPlatform();
            var catalogStore = new LocalCatalogStore(options.DataRoot);
            var sourceOptions = new StandaloneGameSourceOptions
            {
                ScanSteam = settings.ScanSteam,
                ScanEpic = settings.ScanEpic,
                ScanXbox = settings.ScanXbox,
                SteamApiKey = settings.SteamApiKey,
                SteamId64 = settings.SteamId64,
                AutoSyncOwnedSteam = settings.AutoSyncOwnedSteam
            };

            return new StandaloneGameSource(
                catalogStore: catalogStore,
                processLauncher: platform,
                registry: platform,
                processInspector: platform,
                installedAppsInspector: platform,
                options: sourceOptions);
        }

        private ContextMenu BuildHostMenu()
        {
            var menu = new ContextMenu();

            var toggleFullscreen = new MenuItem { Header = "切换全屏 / 窗口 (F11)" };
            toggleFullscreen.Click += (s, e) => ApplyDisplayMode(!isFullscreen);
            menu.Items.Add(toggleFullscreen);

            var refreshLibrary = new MenuItem { Header = "重新扫描游戏库" };
            refreshLibrary.Click += (s, e) => TriggerLibraryRefresh(force: true);
            menu.Items.Add(refreshLibrary);

            var openQuickPanel = new MenuItem { Header = "启动独立快捷面板 (Ctrl+Alt+P)" };
            openQuickPanel.Click += (s, e) => LaunchQuickPanel();
            menu.Items.Add(openQuickPanel);

            menu.Items.Add(new Separator());

            var exit = new MenuItem { Header = "退出 Modular Shell" };
            exit.Click += (s, e) => Close();
            menu.Items.Add(exit);

            return menu;
        }

        private void OnWindowLoaded(object sender, RoutedEventArgs e)
        {
            gamepadHost.SetWindowActive(IsActive);
            if (settings.AutoSyncOwnedSteam
                && !string.IsNullOrWhiteSpace(settings.SteamApiKey)
                && !string.IsNullOrWhiteSpace(settings.SteamId64))
            {
                TriggerLibraryRefresh(force: true);
            }
        }

        private void OnWindowActivated(object sender, EventArgs e)
        {
            gamepadHost.SetWindowActive(true);
        }

        private void OnWindowDeactivated(object sender, EventArgs e)
        {
            gamepadHost.SetWindowActive(false);
        }

        private void TriggerLibraryRefresh(bool force = false)
        {
            if (closed)
                return;

            Task refreshTask;
            if (gameSource is StandaloneGameSource standaloneSource)
            {
                refreshTask = standaloneSource.RefreshAsync(lifetimeCts.Token, force);
            }
            else if (gameSource is IGameLibraryRefresh refreshable)
            {
                refreshTask = refreshable.RefreshAsync(lifetimeCts.Token);
            }
            else
            {
                return;
            }

            refreshTask.ContinueWith(t =>
            {
                if (closed)
                    return;

                if (t.IsFaulted && t.Exception != null)
                {
                    string message = t.Exception.GetBaseException().Message;
                    Dispatcher.BeginInvoke(new Action(() =>
                    {
                        if (closed)
                            return;
                        shellControl.SetSession("刷新游戏库失败：" + message, false);
                    }));
                }
            }, TaskScheduler.Default);
        }

        /// <summary>在无边框全屏与 1280×760 窗口化之间切换。</summary>
        public void ApplyDisplayMode(bool fullscreen)
        {
            isFullscreen = fullscreen;
            if (fullscreen)
            {
                WindowState = WindowState.Normal;
                WindowStyle = WindowStyle.None;
                ResizeMode = ResizeMode.NoResize;
                WindowState = WindowState.Maximized;
            }
            else
            {
                WindowState = WindowState.Normal;
                WindowStyle = WindowStyle.SingleBorderWindow;
                ResizeMode = ResizeMode.CanResize;
                Width = WindowedWidth;
                Height = WindowedHeight;
            }
        }

        /// <summary>显式启动独立快捷面板进程，失败时仅更新状态栏不影响主界面浏览。</summary>
        public void LaunchQuickPanel()
        {
            try
            {
                if (!sessionBusy)
                {
                    UpdateQuickPanelContext(shellControl.SelectedItem ?? lastSelectedItem, "浏览中");
                }
                quickPanel.Start(packageRoot, options.DataRoot);
            }
            catch (Exception ex)
            {
                shellControl.SetSession("快捷面板启动失败：" + ex.Message, false);
            }
        }

        private void UpdateQuickPanelContext(GameItem item, string state)
        {
            string id = StandaloneGameSource.ToQuickPanelId(item);
            string title = item != null && !string.IsNullOrWhiteSpace(item.Title) ? item.Title : "游戏首页";
            quickPanel.Update(id, title, string.IsNullOrWhiteSpace(state) ? "浏览中" : state);
        }

        private void OnSelectionChanged(GameItem item)
        {
            if (closed)
                return;

            lastSelectedItem = item;
            if (!sessionBusy)
            {
                UpdateQuickPanelContext(item, "浏览中");
            }
        }

        private void OnPreviewKeyDown(object sender, KeyEventArgs e)
        {
            Key key = e.Key == Key.System ? e.SystemKey : e.Key;
            if (key == Key.F11)
            {
                ApplyDisplayMode(!isFullscreen);
                e.Handled = true;
                return;
            }

            if (key == Key.P && (Keyboard.Modifiers & (ModifierKeys.Control | ModifierKeys.Alt)) == (ModifierKeys.Control | ModifierKeys.Alt))
            {
                LaunchQuickPanel();
                e.Handled = true;
            }
        }

        private void OnSessionChanged(GameSessionState state)
        {
            if (closed || state == null) return;
            Dispatcher.BeginInvoke(new Action(() =>
            {
                if (closed) return;
                sessionBusy = state.Busy;
                GameItem targetItem = state.Item ?? shellControl.SelectedItem ?? lastSelectedItem;
                gamepadHost.SetGameSessionBusy(state.Busy);
                UpdateQuickPanelContext(targetItem, state.State ?? (state.Busy ? "运行中" : "浏览中"));
                shellControl.SetSession(state.Message ?? state.State ?? "可继续浏览", state.Busy);
            }));
        }

        private void OnWindowClosed(object sender, EventArgs e)
        {
            closed = true;
            lifetimeCts.Cancel();
            Activated -= OnWindowActivated;
            Deactivated -= OnWindowDeactivated;
            shellControl.SelectionChanged -= OnSelectionChanged;
            gamepadHost.Dispose();
            if (sessionEvents != null)
            {
                sessionEvents.SessionChanged -= OnSessionChanged;
                sessionEvents = null;
            }
            if (ownedGameSource != null)
                ownedGameSource.Dispose();
            if (ownedTrophyService != null)
                ownedTrophyService.Dispose();
            quickPanel.Dispose();
            lifetimeCts.Dispose();
        }
    }
}
