using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32;

namespace Altro.Setup {
    internal sealed class InstalledCopy {
        public string Code, Folder;
        public Version Version;
        public bool Machine;
        public bool Has(string feature) { return Engine.MsiQueryFeatureState(Code, feature) == 3; }
    }

    internal sealed class Engine {
        const string Msi = "msi.dll";
        const string UpgradeCode = "{08B3C406-2E04-4FE4-849C-268C39CF041B}";
        [DllImport(Msi, CharSet=CharSet.Unicode)] static extern uint MsiEnumRelatedProducts(string upgrade, uint reserved, uint index, StringBuilder code);
        [DllImport(Msi, CharSet=CharSet.Unicode)] static extern uint MsiGetProductInfo(string code, string name, StringBuilder value, ref uint length);
        [DllImport(Msi, CharSet=CharSet.Unicode)] internal static extern int MsiQueryFeatureState(string code, string feature);
        [DllImport(Msi, CharSet=CharSet.Unicode)] static extern uint MsiInstallProduct(string package, string properties);
        [DllImport(Msi, CharSet=CharSet.Unicode)] static extern uint MsiConfigureProductEx(string product, int level, int state, string properties);
        [DllImport(Msi, CharSet=CharSet.Unicode)] static extern uint MsiEnableLog(uint modes, string path, uint attributes);
        [DllImport(Msi)] static extern uint MsiSetInternalUI(uint level, ref IntPtr owner);
        delegate int Handler(IntPtr context, uint type, uint record);
        [DllImport(Msi)] static extern uint MsiSetExternalUIRecord(Handler handler, uint modes, IntPtr context, IntPtr previous);
        [DllImport(Msi)] static extern int MsiRecordGetInteger(uint record, uint field);
        [DllImport(Msi, CharSet=CharSet.Unicode)] static extern uint MsiRecordGetString(uint record, uint field, StringBuilder value, ref uint length);
        [DllImport(Msi, CharSet=CharSet.Unicode)] static extern uint MsiFormatRecord(uint install, uint record, StringBuilder text, ref uint length);

        static string Property(string code, string name) {
            uint size = 0;
            MsiGetProductInfo(code, name, null, ref size);
            var value = new StringBuilder((int)++size);
            uint rc = MsiGetProductInfo(code, name, value, ref size);
            if (rc != 0) throw new System.ComponentModel.Win32Exception((int)rc);
            return value.ToString();
        }
        public static InstalledCopy Detect() {
            var code = new StringBuilder(39);
            uint rc = MsiEnumRelatedProducts(UpgradeCode, 0, 0, code);
            if (rc == 259) return null;
            if (rc != 0) throw new System.ComponentModel.Win32Exception((int)rc);
            string id = code.ToString();
            return new InstalledCopy { Code = id, Version = new Version(Property(id, "VersionString")),
                Folder = Property(id, "InstallLocation").TrimEnd('\\'), Machine = Property(id, "AssignmentType") == "1" };
        }
        static string RegistryText(RegistryHive hive, RegistryView view, string path, string name) {
            using (var root = RegistryKey.OpenBaseKey(hive, view))
            using (var key = root.OpenSubKey(path)) return key == null ? null : key.GetValue(name) as string;
        }
        // A separate NSIS copy must not block maintenance of an existing MSI.
        // Keep the migration guard for first installs and ambiguous locations.
        internal static bool LegacyConflict(InstalledCopy msi, string location) {
            if (msi == null || String.IsNullOrWhiteSpace(location)) return true;
            string path = location.Trim().Trim('"');
            if (path.Length < 3 || path[1] != ':' || (path[2] != '\\' && path[2] != '/')) return true;
            try {
                return String.Equals(Path.GetFullPath(path).TrimEnd('\\'),
                    Path.GetFullPath(msi.Folder).TrimEnd('\\'), StringComparison.OrdinalIgnoreCase)
                    || File.Exists(Path.Combine(msi.Folder, "uninstall.exe"));
            } catch (ArgumentException) { return true; }
              catch (NotSupportedException) { return true; }
              catch (PathTooLongException) { return true; }
        }
        public static bool LegacyConflict(InstalledCopy msi) {
            const string key = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\Altro Browser";
            foreach (RegistryView view in new[] { RegistryView.Registry64, RegistryView.Registry32 })
                foreach (RegistryHive hive in new[] { RegistryHive.CurrentUser, RegistryHive.LocalMachine })
                    if (RegistryText(hive, view, key, "UninstallString") != null &&
                        LegacyConflict(msi, RegistryText(hive, view, key, "InstallLocation"))) return true;
            return false;
        }
        public static bool HasWebView(bool machine) {
            const string client = @"Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
            foreach (RegistryHive hive in new[] { RegistryHive.LocalMachine, RegistryHive.CurrentUser }) {
                if (machine && hive == RegistryHive.CurrentUser) continue;
                foreach (RegistryView view in new[] { RegistryView.Registry32, RegistryView.Registry64 }) {
                    Version runtime;
                    if (Version.TryParse(RegistryText(hive, view, client, "pv"), out runtime) && runtime.Major > 0) return true;
                }
            }
            return false;
        }

        public volatile bool CancelRequested;
        public string Detail = "";
        public Action<int,string,bool> Report;
        public Func<bool> RetryLocked;
        bool cancellable = true, planning = true, reverse, executing, cancelDelivered;
        long total, moved, perRecord;
        int percent;
        string stage = "Prepare";
        readonly Dictionary<string,int> work = new Dictionary<string,int>();
        string activeWork;
        int workTotal, completedWork;

        void PlanWork(bool remove, List<string> selected, InstalledCopy previous) {
            // Some MSI sessions supply no useful execution ticks (for example a
            // one-file cabinet). Count completed actions in the actual execution
            // script as a second, independent progress signal. Do not count the
            // earlier planning pass, which uses the same action names.
            work.Add(remove ? "RemoveFiles" : "InstallFiles", 55);
            bool links = selected.Contains("Menu") || selected.Contains("Desktop");
            if (previous != null && (previous.Has("Menu") || previous.Has("Desktop")))
                work.Add("RemoveShortcuts", 4);
            if (!remove && links) work.Add("CreateShortcuts", 6);
            if (!remove && selected.Count > 1) work.Add("WriteRegistryValues", 9);
            if (remove) work.Add("RemoveRegistryValues", 9);
            if (!remove) { work.Add("RegisterProduct", 3); work.Add("PublishProduct", 2); }
            foreach (int weight in work.Values) workTotal += weight;
        }
        void BeginAction(string action) {
            if (activeWork != null && action != activeWork) {
                completedWork += work[activeWork]; work.Remove(activeWork); activeWork = null;
                percent = Math.Max(percent, 20 + 79 * completedWork / workTotal);
            }
            if (work.ContainsKey(action)) activeWork = action;
        }

        static string Field(uint record, uint field) {
            uint n = 0; MsiRecordGetString(record, field, null, ref n);
            var text = new StringBuilder((int)++n);
            MsiRecordGetString(record, field, text, ref n);
            return text.ToString();
        }
        static string Format(uint record) {
            uint n = 0; MsiFormatRecord(0, record, null, ref n);
            var text = new StringBuilder((int)++n);
            MsiFormatRecord(0, record, text, ref n);
            return text.ToString();
        }

        int Message(IntPtr context, uint message, uint record) {
            // INSTALLMESSAGE_* occupies the high byte; low bits are dialog flags.
            switch (message >> 24) {
                case 1: case 7: Detail = Format(record); return 1;
                case 5: return RetryLocked() ? 4 : 2; // FilesInUse: Retry / Cancel
                case 25: return RetryLocked() ? 4 : 2; // Restart Manager: rescan / cancel
                case 8:
                    perRecord = 0;
                    // Field 1 of an ACTIONSTART *record* is the action name;
                    // the time prefix exists only in formatted log messages.
                    string action = Field(record, 1);
                    if (action == "InstallExecute" || action == "InstallFinalize") executing = true;
                    if (!executing) break;
                    BeginAction(action);
                    switch (action) {
                        case "InstallFiles": case "RemoveFiles": case "WriteRegistryValues": case "RemoveRegistryValues":
                        case "CreateShortcuts": case "RemoveShortcuts": case "RemoveExistingProducts": case "PublishProduct":
                        case "RegisterProduct": case "UnpublishFeatures": case "InstallExecute": case "InstallFinalize": case "Rollback":
                            stage = action; break;
                    }
                    break;
                case 9: moved += perRecord; break;
                case 11:
                    int kind = MsiRecordGetInteger(record, 1), count = MsiRecordGetInteger(record, 2);
                    switch (kind) {
                        case 0: total = count; moved = perRecord = 0;
                            reverse = MsiRecordGetInteger(record, 3) == 1;
                            planning = MsiRecordGetInteger(record, 4) == 1; break;
                        case 1: perRecord = MsiRecordGetInteger(record, 3) == 1 ? count : 0; break;
                        case 2: moved += count; break;
                        case 3: total += count; break;
                    }
                    break;
                case 12:
                    if (MsiRecordGetInteger(record, 1) == 2) cancellable = MsiRecordGetInteger(record, 2) != 0;
                    break;
                default: return 0;
            }
            // 0..10: bytes copied from the embedded cabinet package. 10..20:
            // MSI costing/script generation. 20..99: execution ticks. Only the
            // caller may show 100, after a successful commit.
            if (total > 0) {
                double fraction = Math.Min(1, Math.Max(0, (double)moved / total));
                int next = planning ? 10 + (int)(10 * fraction) : 20 + (int)(79 * fraction);
                percent = reverse ? (int)(99 * (1 - fraction)) : Math.Max(percent, next);
            }
            Report(percent, reverse || CancelRequested ? "Rollback" : stage, cancellable && !reverse);
            if (CancelRequested && !cancelDelivered && cancellable && !reverse) {
                cancelDelivered = true;
                return 2;
            }
            return 1;
        }

        public uint Run(IntPtr window, string log, InstalledCopy previous, bool remove, bool machine, string folder, List<string> selected) {
            PlanWork(remove, selected, previous);
            uint rc = MsiEnableLog(0x3fff, log, 3); // append + flush each line
            if (rc != 0) return rc;
            string scratch = Path.Combine(Path.GetTempPath(), "Altro-" + Guid.NewGuid().ToString("N"));
            Handler callback = Message;
            // INSTALLUILEVEL_UACONLY allows the MSI service to request elevation
            // for a machine install without elevating the wizard itself.
            uint old = MsiSetInternalUI(2 | 0x200, ref window);
            try {
                const uint events = (1u << 1) | (1u << 5) | (1u << 7) | (1u << 8) | (1u << 9)
                                  | (1u << 11) | (1u << 12) | (1u << 25);
                rc = MsiSetExternalUIRecord(callback, events, IntPtr.Zero, IntPtr.Zero);
                if (rc != 0) return rc;
                if (remove) return MsiConfigureProductEx(previous.Code, 0, 2, "REMOVE=ALL REBOOT=ReallySuppress");
                Directory.CreateDirectory(scratch);
                string msi = Path.Combine(scratch, "AltroBrowser.msi");
                using (var input = Assembly.GetExecutingAssembly().GetManifestResourceStream("AltroBrowser.msi"))
                using (var output = new FileStream(msi, FileMode.CreateNew, FileAccess.Write, FileShare.None)) {
                    byte[] buffer = new byte[65536]; int n;
                    while ((n = input.Read(buffer, 0, buffer.Length)) > 0) {
                        if (CancelRequested) return 1602;
                        output.Write(buffer, 0, n);
                        percent = (int)(10 * input.Position / input.Length);
                        Report(percent, "Extract", true);
                    }
                }
                string args = "ALTROWIZARD=1 REBOOT=ReallySuppress ALLUSERS=2 MSIINSTALLPERUSER=" + (machine ? "\"\"" : "1")
                    + " INSTALLFOLDER=\"" + folder + "\" ADDLOCAL=" + String.Join(",", selected);
                if (previous != null && previous.Code.Equals(Build.ProductCode, StringComparison.OrdinalIgnoreCase)) {
                    var missing = new List<string>();
                    foreach (string f in new[] { "Menu", "Desktop", "Startup", "Associations" })
                        if (!selected.Contains(f) && previous.Has(f)) missing.Add(f);
                    var repair = selected.FindAll(previous.Has);
                    // Refresh equal-version files too when repairing a corrected build.
                    if (repair.Count > 0) args += " REINSTALL=" + String.Join(",", repair) + " REINSTALLMODE=vemus";
                    if (missing.Count > 0) args += " REMOVE=" + String.Join(",", missing);
                }
                return CancelRequested ? 1602 : MsiInstallProduct(msi, args);
            } finally {
                MsiSetExternalUIRecord(null, 0, IntPtr.Zero, IntPtr.Zero);
                GC.KeepAlive(callback);
                MsiSetInternalUI(old, ref window);
                MsiEnableLog(0, null, 0);
                try { if (Directory.Exists(scratch)) Directory.Delete(scratch, true); }
                catch (IOException) { /* MSI can temporarily retain a handle after commit. */ }
            }
        }
    }
}
