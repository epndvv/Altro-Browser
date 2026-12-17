using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Drawing;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace Altro.Setup {
    internal static class Program {
        internal static bool Russian = CultureInfo.CurrentUICulture.TwoLetterISOLanguageName == "ru";
        internal static string T(string en, string ru) { return Russian ? ru : en; }
        internal static string LogFile;
        internal static void Log(string message) { File.AppendAllText(LogFile, DateTime.Now.ToString("s") + "  " + message + "\r\n", Encoding.Unicode); }
        internal static void Error(string text, int code) {
            Log(text + " (" + code + ")");
            MessageBox.Show(Form.ActiveForm, text + "\n\n" + T("Code: ", "Код: ") + code + "\n" + T("Log: ", "Журнал: ") + LogFile,
                "Altro Browser", MessageBoxButtons.OK, MessageBoxIcon.Error);
        }
        [STAThread] static int Main(string[] args) {
            // Tauri forwards the browser's own arguments after /ARGS.
            args = args.TakeWhile(arg => !arg.Equals("/ARGS", StringComparison.OrdinalIgnoreCase)).ToArray();
            if (args.Contains("/lang:ru")) Russian = true;
            if (args.Contains("/lang:en")) Russian = false;
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            LogFile = Path.Combine(Path.GetTempPath(), "AltroSetup-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") + "-" + Guid.NewGuid().ToString("N").Substring(0,8) + ".log");
            try { Log("Altro Browser " + Build.Version); }
            catch (Exception ex) { MessageBox.Show(T("Cannot create the log. Check your TEMP folder.", "Не удалось создать журнал. Проверьте доступ к TEMP.") + "\n" + LogFile + "\n" + ex.Message + " (" + ex.HResult + ")", "Altro Browser"); return 1622; }
            try {
                bool first;
                using (var mutex = new Mutex(true, @"Local\AltroBrowser.Setup.08B3C406", out first)) {
                    if (!first) { Error(T("Another Altro wizard is open.", "Другой мастер Altro уже открыт."), 1618); return 1618; }
                    bool update = args.Contains("/UPDATE", StringComparer.OrdinalIgnoreCase);
                    if (update) Log("Update requested");
                    using (var form = new Wizard(update, args.Contains("/P", StringComparer.OrdinalIgnoreCase))) {
                        Application.Run(form); return form.Result;
                    }
                }
            } catch (Exception ex) { Error(ex.Message, ex.HResult); return ex.HResult; }
        }
    }

    internal enum Page { Welcome, License, Folder, Options, Install, Finish }
    internal sealed class Wizard : Form {
        static string T(string en, string ru) { return Program.T(en, ru); }
        static readonly Color Ink = Color.FromArgb(32,33,36), Paper = Color.FromArgb(250,250,248), Muted = Color.FromArgb(87,92,98);
        readonly TableLayoutPanel body = new TableLayoutPanel(), rail = new TableLayoutPanel();
        readonly Panel viewport = new Panel();
        readonly Button back = new Button(), next = new Button(), cancel = new Button();
        readonly List<Page> pages = new List<Page>();
        readonly Dictionary<Page,Label> steps = new Dictionary<Page,Label>();
        readonly string license;
        readonly InstalledCopy installed;
        readonly bool update, passiveUpdate;
        bool legacy;
        bool machine, menu = true, desktop, startup, associate, defaults, accepted, remove, success, cancelled, busy, asking;
        string folder, resultText;
        Page page;
        Engine engine;
        volatile bool allowCancel = true;
        readonly ManualResetEventSlim decision = new ManualResetEventSlim(true);
        ProgressBar bar;
        Label status;
        public int Result = 1602;

        public Wizard(bool update, bool passive) {
            this.update = update;
            installed = Engine.Detect();
            legacy = Engine.LegacyConflict(installed);
            Program.Log("MSI: " + (installed == null ? "none" : installed.Version.ToString()) + " | NSIS conflict: " + legacy);
            if (legacy && installed != null)
                throw new InvalidOperationException(T("Cannot distinguish the MSI and NSIS installation folders. Check the installed copies of Altro.",
                    "Не удалось различить папки MSI и NSIS. Проверьте расположение установленных копий Altro."));
            if (update && (installed == null || installed.Version >= new Version(Build.Version)))
                throw new InvalidOperationException(T("No matching, older MSI installation was found.","Не найдена подходящая MSI-установка предыдущей версии."));
            license = ReadLicense();
            // A bundled license still requires explicit acceptance in the wizard.
            passiveUpdate = update && passive && license == null;
            if (installed != null) {
                machine = installed.Machine; menu = installed.Has("Menu"); desktop = installed.Has("Desktop");
                startup = installed.Has("Startup"); associate = installed.Has("Associations");
                remove = installed.Version > new Version(Build.Version);
            }
            folder = installed == null ? DefaultFolder() : installed.Folder;
            if (passiveUpdate) {
                if (!FolderValid() || !File.Exists(Path.Combine(folder, "Altro Browser.exe")))
                    throw new InvalidOperationException(T("Invalid browser installation folder.", "Не найдена папка установленного браузера."));
            } else {
                pages.Add(Page.Welcome); if (license != null) pages.Add(Page.License);
                pages.AddRange(new[] { Page.Folder, Page.Options });
            }
            pages.AddRange(new[] { Page.Install, Page.Finish });
            Text = passiveUpdate ? T("Updating Altro Browser", "Обновление Altro Browser") : T("Altro Browser Setup", "Установка Altro Browser");
            Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            Font = new Font("Segoe UI", 10); ForeColor = Ink; BackColor = Paper;
            AutoScaleDimensions = new SizeF(96,96); AutoScaleMode = AutoScaleMode.Dpi;
            StartPosition = FormStartPosition.CenterScreen;
            ClientSize = new Size(752,license == null ? 376 : 416); MinimumSize = new Size(676,376);
            var root = new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 2, RowCount = 2 };
            root.ColumnStyles.Add(new ColumnStyle(SizeType.Absolute,190)); root.ColumnStyles.Add(new ColumnStyle(SizeType.Percent,100));
            root.RowStyles.Add(new RowStyle(SizeType.Percent,100)); root.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            Controls.Add(root);
            rail.Dock = DockStyle.Fill; rail.BackColor = Ink; rail.Margin = Padding.Empty; rail.Padding = new Padding(21,24,12,16);
            rail.ColumnCount = 1; rail.ColumnStyles.Add(new ColumnStyle(SizeType.Percent,100));
            var mark = new PictureBox { Size = new Size(60,60), SizeMode = PictureBoxSizeMode.Zoom, Margin = new Padding(0,0,0,4) };
            using (var image = Assembly.GetExecutingAssembly().GetManifestResourceStream("logo.png"))
            using (var bitmap = Image.FromStream(image)) mark.Image = new Bitmap(bitmap);
            Row(rail,mark);
            var brand = LabelFor("Altro Browser",14,true); brand.ForeColor = Color.White; brand.Margin = new Padding(0,0,0,20); Row(rail,brand);
            foreach (Page p in pages) { var label = LabelFor("",10,false); label.Margin=new Padding(0,0,0,6); steps.Add(p,label); Row(rail,label); }
            rail.RowStyles.Add(new RowStyle(SizeType.Percent,100)); rail.RowCount++;
            var version = LabelFor(Build.Version + "   /   Windows x64",9,false); version.ForeColor = Color.Silver; Row(rail,version);
            root.Controls.Add(rail,0,0); root.SetRowSpan(rail,2);
            viewport.Dock = DockStyle.Fill; viewport.Margin = Padding.Empty; viewport.AutoScroll = true; root.Controls.Add(viewport,1,0);
            body.Dock = DockStyle.Top; body.AutoSize = true; body.AutoSizeMode = AutoSizeMode.GrowAndShrink;
            body.Padding = new Padding(26,24,26,10); body.ColumnCount = 1; body.ColumnStyles.Add(new ColumnStyle(SizeType.Percent,100)); viewport.Controls.Add(body);
            var footer = new FlowLayoutPanel { AutoSize=true, Dock=DockStyle.Fill, FlowDirection=FlowDirection.RightToLeft, WrapContents=false,
                Padding=new Padding(8,10,19,10), BackColor=SystemColors.Control, Margin=Padding.Empty };
            foreach (Button b in new[] { cancel,next,back }) { b.AutoSize = true; b.MinimumSize = new Size(88,32); footer.Controls.Add(b); }
            root.Controls.Add(footer,1,1);
            back.Text = T("&Back", "&Назад"); cancel.Text = T("Cancel", "Отмена");
            back.Click += delegate { ShowPage(pages[pages.IndexOf(page)-1]); };
            next.Click += delegate { try { Advance(); } catch (Exception ex) { Program.Error(ex.Message, ex.HResult); } };
            cancel.Click += delegate { Close(); };
            AcceptButton = next; CancelButton = cancel; FormClosing += ClosingWizard;
            ShowPage(pages[0]);
            if (passiveUpdate) Shown += delegate { StartWork(); };
        }

        string ReadLicense() {
            var asm = Assembly.GetExecutingAssembly();
            using (var stream = asm.GetManifestResourceStream(Program.Russian ? "license.ru" : "license.en") ?? asm.GetManifestResourceStream("license.en")) {
                if (stream == null) return null;
                using (var reader = new StreamReader(stream, Encoding.UTF8,true)) return reader.ReadToEnd();
            }
        }
        string RootFolder() { return Environment.GetFolderPath(machine ? Environment.SpecialFolder.ProgramFiles : Environment.SpecialFolder.LocalApplicationData); }
        string DefaultFolder() { return Path.Combine(RootFolder(), machine ? "Altro Browser" : @"Programs\Altro Browser"); }
        static void Row(TableLayoutPanel panel, Control control) {
            int n = panel.RowCount++; panel.RowStyles.Add(new RowStyle(SizeType.AutoSize)); panel.Controls.Add(control,0,n);
        }
        static Label LabelFor(string text, float size, bool bold) {
            return new Label { Text=text, AutoSize=true, Dock=DockStyle.Fill, UseMnemonic=false,
                Font=new Font("Segoe UI",size,bold ? FontStyle.Bold : FontStyle.Regular), Margin=new Padding(0,0,0,9) };
        }
        void Copy(string text) { var l = LabelFor(text,10,false); l.ForeColor = Muted; Row(body,l); }
        CheckBox Check(string text, bool initial, Action<bool> changed) {
            var c = new CheckBox { Text=text, Checked=initial, AutoSize=true, Dock=DockStyle.Fill, Margin=new Padding(0,4,0,5) };
            c.CheckedChanged += delegate { changed(c.Checked); }; Row(body,c); return c;
        }
        RadioButton Radio(string text, bool initial, Action selected) {
            var r = new RadioButton { Text=text, Checked=initial, AutoSize=true, Dock=DockStyle.Fill, Margin=new Padding(0,3,0,5) };
            r.CheckedChanged += delegate { if (r.Checked) selected(); }; Row(body,r); return r;
        }
        void Link(string text, Action action) {
            var l = new LinkLabel { Text=text, AutoSize=true, LinkColor=Color.FromArgb(32,93,160), Margin=new Padding(0,8,0,8) };
            l.LinkClicked += delegate { try { action(); } catch (Exception ex) { Program.Error(ex.Message, ex.HResult); } }; Row(body,l);
        }
        string PageName(Page p) {
            switch (p) {
                case Page.Welcome: return T("Welcome","Приветствие");
                case Page.License: return T("License","Лицензия");
                case Page.Folder: return T("Location","Папка");
                case Page.Options: return T("Options","Параметры");
                case Page.Install: return update ? T("Update","Обновление") : remove ? T("Removal","Удаление") : T("Installation","Установка");
                default: return T("Finish","Завершение");
            }
        }
        void ShowPage(Page p) {
            page = p; body.SuspendLayout();
            foreach (Control old in body.Controls.Cast<Control>().ToArray()) old.Dispose();
            body.RowCount = 0; body.RowStyles.Clear(); viewport.AutoScrollPosition = Point.Empty;
            foreach (var kv in steps) {
                kv.Value.Text = (pages.IndexOf(kv.Key)+1) + ".   " + PageName(kv.Key);
                kv.Value.ForeColor = kv.Key == p ? Color.FromArgb(179,213,251) : Color.FromArgb(190,193,198);
                kv.Value.Font = new Font("Segoe UI",10,kv.Key == p ? FontStyle.Bold : FontStyle.Regular);
            }
            back.Enabled = p != Page.Welcome && p < Page.Install;
            back.Visible = !passiveUpdate;
            next.Visible = !passiveUpdate || p == Page.Finish;
            next.Enabled = p != Page.Install; cancel.Enabled = p != Page.Finish;
            next.Text = p == Page.Finish ? T("Finish","Готово") : p == Page.Options ? T("Install","Установить") : T("&Next","&Далее");
            string title = PageName(p);
            if (p == Page.Welcome) title = installed == null && !legacy ? T("Set up Altro Browser", "Установка Altro Browser") : T("Your installed browser", "Браузер уже установлен");
            if (p == Page.Folder) title = T("Installation folder","Папка установки");
            if (p == Page.Finish) title = success ? (remove ? T("Browser removed","Браузер удалён") : T("Altro Browser is ready","Altro Browser установлен")) : cancelled ? T("Cancelled","Операция отменена") : T("Could not finish","Не удалось завершить");
            Row(body,LabelFor(title,19,true));
            switch (p) {
                case Page.Welcome: Welcome(); break;
                case Page.License:
                    Row(body,new TextBox { Text=license, Multiline=true, ReadOnly=true, ScrollBars=ScrollBars.Vertical, Height=172, Dock=DockStyle.Fill });
                    Check(T("I accept the license terms","Я принимаю условия лицензии"), accepted, v => { accepted=v; next.Enabled=v; }); next.Enabled=accepted; break;
                case Page.Folder: FolderPage(); break;
                case Page.Options: Options(); break;
                case Page.Install:
                    Copy(remove ? T("Removing installed components. Your profile stays on this PC.","Удаляем компоненты браузера. Ваш профиль останется на компьютере.") : folder);
                    bar = new ProgressBar { Height=18, Dock=DockStyle.Fill, Style=ProgressBarStyle.Continuous, Margin=new Padding(0,14,0,9) }; Row(body,bar);
                    status = LabelFor(Stage("Prepare") + "   0%",10,false); Row(body,status); break;
                case Page.Finish:
                    Copy(resultText); if (success && !remove) Copy(folder);
                    Link(T("Open setup log","Открыть журнал"), () => Process.Start("notepad.exe", "\"" + Program.LogFile + "\"")); break;
            }
            body.ResumeLayout(true);
        }
        void Welcome() {
            if (legacy) {
                Copy(T("An earlier installer manages Altro. Remove that copy in Windows Apps, keep its browsing data, then return here.", "Этой копией управляет прежний установщик. Удалите её в приложениях Windows, сохранив данные браузера, затем вернитесь сюда."));
                Link(T("Open installed apps","Открыть список приложений"), () => Process.Start("ms-settings:appsfeatures")); next.Text=T("Check again","Проверить снова");
            } else if (installed != null) {
                Copy(T("Installed: ","Установлено: ") + installed.Version + "\n" + installed.Folder);
                var upgrade = Radio(installed.Version == new Version(Build.Version) ? T("Repair or change options","Восстановить или изменить параметры") : T("Update to ","Обновить до ") + Build.Version, !remove, () => { remove=false; next.Text=T("Next","Далее"); });
                upgrade.Enabled = installed.Version <= new Version(Build.Version);
                if (!update) Radio(T("Remove Altro Browser","Удалить Altro Browser"), remove, () => { remove=true; next.Text=T("Remove","Удалить"); });
                if (!upgrade.Enabled) Copy(T("This package is older than your installed version.","Этот пакет старее установленной версии."));
                if (remove) next.Text=T("Remove","Удалить");
            } else {
                Copy(T("Choose where to install Altro Browser and how to open it from Windows.", "Выберите папку для Altro Browser и настройте его запуск из Windows."));
                Copy(T("The browser is included in this package. The default installation is just for you and needs no administrator rights.", "Браузер уже включён в пакет. По умолчанию он будет доступен только вам; права администратора не нужны."));
            }
        }
        void FolderPage() {
            TextBox path = new TextBox { Text=folder, Dock=DockStyle.Fill, ReadOnly=installed != null };
            var hint = LabelFor("",10,false); hint.ForeColor=Muted;
            Action updateHint = () => hint.Text=installed == null ? T("Choose a subfolder of ","Выберите подпапку в ") + RootFolder() : T("Updates use the existing location.","При обновлении сохраняется прежняя папка.");
            Action<bool> scope = all => { machine=all; folder=DefaultFolder(); path.Text=folder; updateHint(); };
            Radio(T("Just for me · no elevation","Только для меня · без прав администратора"), !machine, () => scope(false)).Enabled = installed == null;
            Radio(T("Everyone on this PC · administrator required","Для всех пользователей · нужны права администратора"), machine, () => scope(true)).Enabled = installed == null;
            updateHint(); Row(body,hint);
            var row = new TableLayoutPanel { ColumnCount=2, RowCount=1, Dock=DockStyle.Fill, AutoSize=true, Margin=Padding.Empty };
            row.ColumnStyles.Add(new ColumnStyle(SizeType.Percent,100)); row.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize)); row.Controls.Add(path,0,0);
            path.TextChanged += delegate { folder = path.Text; };
            var browse = new Button { Text=T("Browse…","Обзор…"), AutoSize=true, Enabled=installed==null, Margin=Padding.Empty };
            browse.Click += delegate { using (var d = new FolderBrowserDialog { Description=T("Choose the browser folder","Выберите папку браузера"), SelectedPath=Directory.Exists(folder) ? folder : RootFolder(), ShowNewFolderButton=false }) if (d.ShowDialog(this)==DialogResult.OK) path.Text=Path.Combine(d.SelectedPath,"Altro Browser"); };
            row.Controls.Add(browse,1,0); Row(body,row);
        }
        void Options() {
            Copy(machine ? T("These options apply to everyone on this PC.","Эти параметры действуют для всех пользователей компьютера.") : T("These options apply to your Windows account.","Эти параметры действуют для вашей учётной записи Windows."));
            Check(T("Shortcut in Start","Ярлык в меню «Пуск»"),menu,v => menu=v);
            Check(T("Shortcut on the desktop","Ярлык на рабочем столе"),desktop,v => desktop=v);
            Check(T("Start Altro when signing in to Windows","Запускать Altro при входе в Windows"),startup,v => startup=v);
            CheckBox open = null;
            Check(T("Register Altro for HTTP, HTTPS and .html files","Зарегистрировать Altro для HTTP, HTTPS и файлов .html"),associate,v => { associate=v; open.Enabled=v; if (!v) open.Checked=false; });
            open = Check(T("Choose Altro as my default browser in Windows Settings","Выбрать Altro по умолчанию в параметрах Windows"),defaults,v => defaults=v);
            open.Enabled=associate; open.Margin=new Padding(20,1,0,6);
        }
        bool FolderValid() {
            string root=RootFolder().TrimEnd('\\')+"\\";
            if (!Path.IsPathRooted(folder) || folder.IndexOfAny(Path.GetInvalidPathChars()) >= 0) return false;
            folder=Path.GetFullPath(folder).TrimEnd('\\');
            if (!folder.StartsWith(root,StringComparison.OrdinalIgnoreCase) || folder.Length > 210 || folder.Substring(root.Length).Split('\\').Any(s => s.Length==0 || s.EndsWith(".") || s.EndsWith(" ") || s.IndexOfAny(Path.GetInvalidFileNameChars())>=0)) return false;
            for (var dir=new DirectoryInfo(folder); dir!=null; dir=dir.Parent)
                if (dir.Exists && (dir.Attributes & FileAttributes.ReparsePoint)!=0) return false;
            return !File.Exists(folder) && (installed != null || !Directory.Exists(folder) || !Directory.EnumerateFileSystemEntries(folder).Any());
        }
        void Advance() {
            if (page == Page.Finish) { Close(); return; }
            if (page == Page.Welcome && legacy) {
                if (!Engine.LegacyConflict(installed)) { legacy=false; ShowPage(Page.Welcome); }
                else Program.Error(T("The previous installation is still registered.","Прежняя установка всё ещё зарегистрирована."),1638);
                return;
            }
            if (page == Page.Welcome && remove) {
                if (MessageBox.Show(this,T("Remove the browser and its Windows integrations? Your browsing profile will be kept.","Удалить браузер и его компоненты Windows? Профиль браузера сохранится."), Text, MessageBoxButtons.YesNo, MessageBoxIcon.Question, MessageBoxDefaultButton.Button2)==DialogResult.Yes) StartWork();
                return;
            }
            if ((page==Page.Folder || page==Page.Options) && !FolderValid()) {
                Program.Error(T("Choose an empty, local subfolder (not a link) in ","Выберите пустую локальную подпапку (не ссылку) в ") + RootFolder(), 267); return;
            }
            if (page==Page.Options) { StartWork(); return; }
            ShowPage(pages[pages.IndexOf(page)+1]);
        }
        async Task<bool> CloseBrowser() {
            int retries = passiveUpdate ? 30 : 0;
            while (true) {
                var running = Process.GetProcessesByName("Altro Browser");
                if (running.Length == 0) return true;
                foreach (var process in running) process.Dispose();
                if (retries-- > 0) {
                    await Task.Delay(100);
                    if (IsDisposed) return false;
                    continue;
                }
                if (MessageBox.Show(this,T("Save your work and close all Altro Browser windows, then choose Retry.","Сохраните работу и закройте все окна Altro Browser, затем нажмите «Повторить»."),Text,MessageBoxButtons.RetryCancel,MessageBoxIcon.Information)!=DialogResult.Retry) return false;
            }
        }
        string Stage(string id) {
            switch (id) {
                case "Extract": return T("Unpacking the installer","Распаковка пакета");
                case "InstallFiles": return T("Installing browser files","Установка файлов браузера");
                case "RemoveFiles": case "RemoveExistingProducts": return T("Removing previous files","Удаление прежних файлов");
                case "CreateShortcuts": return T("Creating shortcuts","Создание ярлыков");
                case "RemoveShortcuts": return T("Removing shortcuts","Удаление ярлыков");
                case "WriteRegistryValues": case "RegisterProduct": case "PublishProduct": return T("Registering components","Регистрация компонентов");
                case "RemoveRegistryValues": case "UnpublishFeatures": return T("Unregistering components","Снятие регистрации");
                case "Rollback": return T("Undoing changes","Откат изменений");
                case "InstallExecute": case "InstallFinalize": return T("Applying changes","Применение изменений");
                default: return T("Preparing Windows Installer","Подготовка Windows Installer");
            }
        }
        async void StartWork() {
            try {
                if (!remove && !Engine.HasWebView(machine)) {
                    Program.Log("Prerequisite missing (5100): WebView2 Runtime");
                    if (MessageBox.Show(this,T("Install Microsoft Edge WebView2 Runtime first, then retry. Open Microsoft's download page?", "Сначала установите Microsoft Edge WebView2 Runtime и повторите попытку. Открыть страницу Microsoft?") + "\n\n5100 · " + Program.LogFile,Text,MessageBoxButtons.YesNo,MessageBoxIcon.Warning)==DialogResult.Yes)
                        Process.Start("https://developer.microsoft.com/microsoft-edge/webview2/#download");
                    return;
                }
                if (!await CloseBrowser()) return;
                var current=Engine.Detect();
                if ((current==null ? null : current.Code)!=(installed==null ? null : installed.Code)
                    || (current != null && (!String.Equals(current.Folder,installed.Folder,StringComparison.OrdinalIgnoreCase)
                        || current.Machine != installed.Machine || current.Version != installed.Version))
                    || Engine.LegacyConflict(current)) {
                    Program.Error(T("The installation changed. Restart this wizard.","Установка изменилась. Откройте мастер заново."),1638); return;
                }
                var features=new List<string> { "Core" };
                if (menu) features.Add("Menu"); if (desktop) features.Add("Desktop"); if (startup) features.Add("Startup"); if (associate) features.Add("Associations");
                engine=new Engine(); busy=true;
                if (page != Page.Install) ShowPage(Page.Install);
                engine.Report = (value,step,canCancel) => {
                    decision.Wait();
                    Invoke((Action)delegate {
                        allowCancel=canCancel && !engine.CancelRequested; cancel.Enabled=allowCancel;
                        bar.Value=value; status.Text=Stage(step)+"   "+value+"%";
                    });
                };
                engine.RetryLocked = () => (bool)Invoke((Func<bool>)(() => MessageBox.Show(this,T("A file is still in use. Close the application and retry.","Файл ещё используется. Закройте приложение и повторите попытку."),Text,MessageBoxButtons.RetryCancel,MessageBoxIcon.Warning)==DialogResult.Retry));
                IntPtr owner=Handle;
                Program.Log((remove ? "Remove" : "Install") + ": " + folder + " | " + String.Join(",",features));
                uint rc=await Task.Run(() => engine.Run(owner,Program.LogFile,installed,remove,machine,folder,features));
                Result=(int)rc; success=rc==0 || rc==3010; cancelled=rc==1602; busy=false;
                Program.Log("Windows Installer result: " + rc);
                if (success) {
                    bar.Value=100; status.Text=T("Complete","Готово")+"   100%"; status.Refresh(); bar.Refresh();
                    resultText=remove ? T("Your browsing profile has been kept.","Ваш профиль браузера сохранён.") : T("The browser is installed in this folder:","Браузер установлен в папку:");
                    if (rc==3010) resultText+="\n"+T("Restart Windows to finish.","Перезапустите Windows для завершения.");
                } else if (cancelled) resultText=T("Setup stopped. Windows Installer has finished processing the cancellation.","Мастер остановлен. Windows Installer завершил обработку отмены.");
                else resultText=T("Windows could not complete the operation. ","Windows не удалось завершить операцию. ") + new Win32Exception((int)rc).Message + "\n" + engine.Detail + "\n\n" + T("Code: ","Код: ") + rc + "\n" + Program.LogFile;
                if (update && rc == 0) {
                    var copy = Engine.Detect();
                    if (copy == null || copy.Code != Build.ProductCode || copy.Version != new Version(Build.Version) ||
                        !String.Equals(copy.Folder, folder, StringComparison.OrdinalIgnoreCase))
                        throw new InvalidOperationException(T("Could not confirm the installed version.","Не удалось подтвердить установленную версию."));
                    using (var child=Process.Start(new ProcessStartInfo(Path.Combine(copy.Folder,"Altro Browser.exe")) { UseShellExecute=false, WorkingDirectory=copy.Folder }))
                        Program.Log("Restart requested: " + copy.Version + ", PID " + child.Id);
                }
                ShowPage(Page.Finish);
                if (passiveUpdate && rc == 0) Close();
                if (success && !remove && defaults && associate) Process.Start("ms-settings:defaultapps");
            } catch (Exception ex) {
                busy=false; Program.Error(ex.Message,ex.HResult);
                if (page==Page.Install) { success=false; Result=ex.HResult; resultText=ex.Message + "\n" + Program.LogFile; ShowPage(Page.Finish); }
            } finally {
                // A failed prerequisite or a cancelled retry must not leave a progress-only window open.
                if (passiveUpdate && !IsDisposed && page == Page.Install && !busy) {
                    page = Page.Finish;
                    Close();
                }
            }
        }
        void ClosingWizard(object sender, FormClosingEventArgs e) {
            if (page==Page.Finish) return;
            e.Cancel=true;
            if (asking || (busy && !allowCancel)) return;
            asking=true; decision.Reset();
            try {
                if (MessageBox.Show(this,busy ? T("Cancel and undo the changes made by this installation?","Отменить операцию и откатить внесённые изменения?") : T("Exit the wizard? No changes have been made.","Закрыть мастер? Изменения ещё не внесены."),Text,MessageBoxButtons.YesNo,MessageBoxIcon.Question,MessageBoxDefaultButton.Button2)!=DialogResult.Yes) return;
                if (busy) { engine.CancelRequested=true; cancel.Enabled=false; allowCancel=false; }
                else { e.Cancel=false; Program.Log("Wizard closed"); }
            } finally { asking=false; decision.Set(); }
        }
    }
}
