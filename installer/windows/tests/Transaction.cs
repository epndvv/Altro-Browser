using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;

namespace Altro.Setup {
    // Built only by smoke.ps1 with a private ProductCode/UpgradeCode, folder,
    // registry namespace and shortcut names. Never operate on a regular copy.
    static class Transaction {
        [STAThread] static int Main(string[] args) {
            string operation = args[0], folder = args[1], log = args[2];
            InstalledCopy old = Engine.Detect();
            var sample = new InstalledCopy { Folder = folder };
            if (!Engine.LegacyConflict(null, folder) || !Engine.LegacyConflict(sample, null)
                || !Engine.LegacyConflict(sample, "\"" + folder + "\\\"")
                || !Engine.LegacyConflict(sample, folder.ToUpperInvariant())
                || Engine.LegacyConflict(sample, "\"" + folder + "-nsis\""))
                throw new InvalidOperationException("MSI/NSIS folder detection failed.");
            if (old != null && !String.Equals(old.Folder,folder,StringComparison.OrdinalIgnoreCase))
                throw new InvalidOperationException("Unexpected test product location: " + old.Folder);
            var engine = new Engine();
            string lastStage = null;
            bool executing = false;
            int highest = 0;
            engine.Report = (percent,stage,canCancel) => {
                if (lastStage != stage) Console.WriteLine("{0,2}% {1}",percent,stage);
                lastStage = stage;
                highest = Math.Max(highest, percent);
                if (stage == "InstallExecute" || stage == "InstallFinalize") executing = true;
                if (operation == "cancel" && executing && canCancel && stage == "CreateShortcuts") engine.CancelRequested = true;
            };
            engine.RetryLocked = () => false;
            var features = new List<string> { "Core" };
            if (operation == "install" || operation == "cancel") features.AddRange(new[] { "Menu", "Desktop", "Associations" });
            uint result = engine.Run(IntPtr.Zero,log,old,operation == "remove",false,folder,features);
            Console.WriteLine("MSI {0}. {1}", result, engine.Detail);
            if (result != (operation == "cancel" ? 1602u : 0u)) return 1;
            if (operation == "install" && highest <= 20) throw new Exception("No MSI execution progress received.");
            var now = Engine.Detect();
            string exe = Path.Combine(folder,"Altro Wizard QA.exe");
            if (operation == "remove") return now == null && !File.Exists(exe) ? 0 : 1;
            if (now == null || now.Machine || !File.Exists(exe)) return 1;
            if (new Version(FileVersionInfo.GetVersionInfo(exe).FileVersion).Major != now.Version.Major) return 1;
            if (operation == "cancel") return old != null && now.Code == old.Code && now.Has("Desktop") ? 0 : 1;
            return now.Code == Build.ProductCode && now.Has("Associations") == (operation == "install") ? 0 : 1;
        }
    }
}
