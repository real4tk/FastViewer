// FastViewer 1.32.0: Windows' save (and open) window, opened in the folder FastViewer asks for, every time.
// WPF's SaveFileDialog on .NET Framework is the old GetSaveFileName window. Its InitialDirectory loses against the
// folder Windows remembers for the app (a user found Save clip opening in Downloads instead of next to the video).
// This opens the newer IFileSaveDialog/IFileOpenDialog directly and calls SetFolder, which Windows always honours
// ("a folder that is always selected when the dialog is opened, regardless of previous user action").
// Should that window fail to open, WPF's dialog is used as before.

using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows;
using System.Windows.Interop;

namespace FastViewer
{
    static class FileDialogs
    {
        // Tests (--hunt --case savefolder): instead of waiting for a person, the dialog reports the folder it opened in
        // and closes itself. Only ever set on a desktop nobody sees (see TestDesktopHidden).
        internal static Action<string> TestFolderShown;
        internal static string LastWay; // tests: "own" (IFileDialog) or "wpf" (the fallback)

        // The path to save to, or null when cancelled. filter: "MP4 video|*.mp4" (pairs, as WPF's Filter).
        public static string Save(Window owner, string title, string folder, string fileName, string defaultExt, string filter)
        {
            try { return Run(owner, true, title, folder, fileName, defaultExt, filter); }
            catch (Exception ex)
            {
                LastWay = "wpf (" + ex.Message + ")"; if (TestFolderShown != null) return null; // (tests: never Windows' old window)
                var dlg = new Microsoft.Win32.SaveFileDialog { Title = title, FileName = fileName, DefaultExt = defaultExt, Filter = filter };
                if (Directory.Exists(folder ?? "")) dlg.InitialDirectory = folder;
                return dlg.ShowDialog(owner) == true ? dlg.FileName : null;
            }
        }

        public static string Open(Window owner, string title, string folder, string filter)
        {
            try { return Run(owner, false, title, folder, null, null, filter); }
            catch (Exception ex)
            {
                LastWay = "wpf (" + ex.Message + ")"; if (TestFolderShown != null) return null; // (tests: never Windows' old window)
                var dlg = new Microsoft.Win32.OpenFileDialog { Title = title, Filter = filter };
                if (Directory.Exists(folder ?? "")) dlg.InitialDirectory = folder;
                return dlg.ShowDialog(owner) == true ? dlg.FileName : null;
            }
        }

        static string Run(Window owner, bool save, string title, string folder, string fileName, string defaultExt, string filter)
        {
            var dialog = (IFileDialog)Activator.CreateInstance(Type.GetTypeFromCLSID(save ? CLSID_FileSaveDialog : CLSID_FileOpenDialog));
            uint cookie = 0;
            Events events = null;
            try
            {
                uint options;
                dialog.GetOptions(out options);
                options |= FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR;
                options |= save ? FOS_OVERWRITEPROMPT | FOS_NOREADONLYRETURN : FOS_FILEMUSTEXIST;
                dialog.SetOptions(options);
                if (!string.IsNullOrEmpty(title)) dialog.SetTitle(title);
                var specs = Filters(filter);
                if (specs.Length > 0) { dialog.SetFileTypes((uint)specs.Length, specs); dialog.SetFileTypeIndex(1); }
                if (!string.IsNullOrEmpty(defaultExt)) dialog.SetDefaultExtension(defaultExt.TrimStart('.'));
                if (!string.IsNullOrEmpty(fileName)) dialog.SetFileName(fileName);
                if (!string.IsNullOrEmpty(folder) && Directory.Exists(folder))
                {
                    IShellItem item;
                    var iid = IID_IShellItem;
                    if (SHCreateItemFromParsingName(folder, IntPtr.Zero, ref iid, out item) >= 0 && item != null)
                    {
                        dialog.SetFolder(item); // (not SetDefaultFolder: that one loses against the remembered folder)
                        Marshal.ReleaseComObject(item);
                    }
                }
                if (TestFolderShown != null)
                {
                    if (!TestDesktopHidden()) { LastWay = "refused: this desktop is on the screen"; return null; } // (never a test dialog in front of the person)
                    events = new Events { Report = TestFolderShown };
                    dialog.Advise(events, out cookie);
                }
                IntPtr hwnd = owner != null ? new WindowInteropHelper(owner).Handle : IntPtr.Zero;
                LastWay = "own";
                int hr = dialog.Show(hwnd);
                if (hr == ERROR_CANCELLED_HR) return null;
                if (hr < 0) Marshal.ThrowExceptionForHR(hr);
                IShellItem result;
                dialog.GetResult(out result);
                try { return PathOf(result); }
                finally { Marshal.ReleaseComObject(result); }
            }
            finally
            {
                if (cookie != 0) try { dialog.Unadvise(cookie); } catch { }
                Marshal.ReleaseComObject(dialog);
            }
        }

        static COMDLG_FILTERSPEC[] Filters(string filter)
        {
            var list = new List<COMDLG_FILTERSPEC>();
            if (!string.IsNullOrEmpty(filter))
            {
                var parts = filter.Split('|');
                for (int i = 0; i + 1 < parts.Length; i += 2) list.Add(new COMDLG_FILTERSPEC { pszName = parts[i], pszSpec = parts[i + 1] });
            }
            return list.ToArray();
        }

        static string PathOf(IShellItem item)
        {
            IntPtr p;
            item.GetDisplayName(SIGDN_FILESYSPATH, out p);
            try { return Marshal.PtrToStringUni(p); }
            finally { Marshal.FreeCoTaskMem(p); }
        }

        // Tests: true only when this process's windows are on a desktop the person at the PC can't see (another window
        // station, or a desktop that isn't the one on the screen).
        internal static bool TestDesktopHidden()
        {
            string station = ObjectName(GetProcessWindowStation());
            if (!string.Equals(station, "WinSta0", StringComparison.OrdinalIgnoreCase)) return station != null;
            string mine = ObjectName(GetThreadDesktop(GetCurrentThreadId()));
            IntPtr input = OpenInputDesktop(0, false, 0x0001);
            if (input == IntPtr.Zero) return false; // (can't tell: treat as visible)
            try
            {
                string shown = ObjectName(input);
                return mine != null && shown != null && !string.Equals(mine, shown, StringComparison.OrdinalIgnoreCase);
            }
            finally { CloseDesktop(input); }
        }

        internal static string DesktopDescription()
        {
            IntPtr input = OpenInputDesktop(0, false, 0x0001);
            string shown = input == IntPtr.Zero ? "(can't open)" : ObjectName(input);
            if (input != IntPtr.Zero) CloseDesktop(input);
            return "station " + ObjectName(GetProcessWindowStation()) + ", desktop " + ObjectName(GetThreadDesktop(GetCurrentThreadId())) + ", on screen " + shown;
        }

        static string ObjectName(IntPtr handle)
        {
            if (handle == IntPtr.Zero) return null;
            var buffer = new StringBuilder(256);
            int needed;
            return GetUserObjectInformation(handle, 2, buffer, buffer.Capacity * 2, out needed) ? buffer.ToString() : null;
        }

        // Tests: reports the folder the dialog shows once it has opened, then closes it.
        [ComVisible(true)]
        class Events : IFileDialogEvents
        {
            public Action<string> Report;
            bool done;
            public int OnFileOk(IFileDialog d) { return 0; }
            public int OnFolderChanging(IFileDialog d, IShellItem f) { return 0; }
            public int OnFolderChange(IFileDialog d)
            {
                if (done) return 0;
                done = true;
                string path = null;
                try { IShellItem f; d.GetFolder(out f); path = PathOf(f); Marshal.ReleaseComObject(f); }
                catch (Exception ex) { path = "(no folder: " + ex.Message + ")"; }
                try { Report(path); } catch { }
                d.Close(ERROR_CANCELLED_HR);
                return 0;
            }
            public int OnSelectionChange(IFileDialog d) { return 0; }
            public int OnShareViolation(IFileDialog d, IShellItem f, out int response) { response = 0; return 0; }
            public int OnTypeChange(IFileDialog d) { return 0; }
            public int OnOverwrite(IFileDialog d, IShellItem f, out int response) { response = 0; return 0; }
        }

        // ---------------------------------------------------------------- Windows

        static readonly Guid CLSID_FileSaveDialog = new Guid("C0B4E2F3-BA21-4773-8DBA-335EC946EB8B");
        static readonly Guid CLSID_FileOpenDialog = new Guid("DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7");
        static readonly Guid IID_IShellItem = new Guid("43826D1E-E718-42EE-BC55-A1E261C37BFE");
        const uint FOS_OVERWRITEPROMPT = 0x2, FOS_NOCHANGEDIR = 0x8, FOS_FORCEFILESYSTEM = 0x40, FOS_PATHMUSTEXIST = 0x800,
                   FOS_FILEMUSTEXIST = 0x1000, FOS_NOREADONLYRETURN = 0x8000;
        const uint SIGDN_FILESYSPATH = 0x80058000;
        const int ERROR_CANCELLED_HR = unchecked((int)0x800704C7);

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        internal struct COMDLG_FILTERSPEC
        {
            [MarshalAs(UnmanagedType.LPWStr)] public string pszName;
            [MarshalAs(UnmanagedType.LPWStr)] public string pszSpec;
        }

        [ComImport, Guid("42f85136-db7e-439c-85f1-e4075d135fc8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        internal interface IFileDialog
        {
            [PreserveSig] int Show(IntPtr parent);
            void SetFileTypes(uint count, [MarshalAs(UnmanagedType.LPArray)] COMDLG_FILTERSPEC[] specs);
            void SetFileTypeIndex(uint index);
            void GetFileTypeIndex(out uint index);
            void Advise(IFileDialogEvents events, out uint cookie);
            void Unadvise(uint cookie);
            void SetOptions(uint options);
            void GetOptions(out uint options);
            void SetDefaultFolder(IShellItem item);
            void SetFolder(IShellItem item);
            void GetFolder(out IShellItem item);
            void GetCurrentSelection(out IShellItem item);
            void SetFileName([MarshalAs(UnmanagedType.LPWStr)] string name);
            void GetFileName([MarshalAs(UnmanagedType.LPWStr)] out string name);
            void SetTitle([MarshalAs(UnmanagedType.LPWStr)] string title);
            void SetOkButtonLabel([MarshalAs(UnmanagedType.LPWStr)] string text);
            void SetFileNameLabel([MarshalAs(UnmanagedType.LPWStr)] string label);
            void GetResult(out IShellItem item);
            void AddPlace(IShellItem item, int place);
            void SetDefaultExtension([MarshalAs(UnmanagedType.LPWStr)] string ext);
            void Close(int hr);
            void SetClientGuid(ref Guid guid);
            void ClearClientData();
            void SetFilter(IntPtr filter);
        }

        [ComImport, Guid("973510DB-7D7F-452B-8975-74A85828D354"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        internal interface IFileDialogEvents
        {
            [PreserveSig] int OnFileOk(IFileDialog d);
            [PreserveSig] int OnFolderChanging(IFileDialog d, IShellItem folder);
            [PreserveSig] int OnFolderChange(IFileDialog d);
            [PreserveSig] int OnSelectionChange(IFileDialog d);
            [PreserveSig] int OnShareViolation(IFileDialog d, IShellItem item, out int response);
            [PreserveSig] int OnTypeChange(IFileDialog d);
            [PreserveSig] int OnOverwrite(IFileDialog d, IShellItem item, out int response);
        }

        [ComImport, Guid("43826D1E-E718-42EE-BC55-A1E261C37BFE"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        internal interface IShellItem
        {
            void BindToHandler(IntPtr pbc, ref Guid bhid, ref Guid riid, out IntPtr ppv);
            void GetParent(out IShellItem parent);
            void GetDisplayName(uint sigdn, out IntPtr name);
            void GetAttributes(uint mask, out uint attributes);
            void Compare(IShellItem other, uint hint, out int order);
        }

        [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
        static extern int SHCreateItemFromParsingName(string path, IntPtr bindContext, ref Guid riid, out IShellItem item);
        [DllImport("user32.dll")] static extern IntPtr GetProcessWindowStation();
        [DllImport("user32.dll")] static extern IntPtr GetThreadDesktop(uint threadId);
        [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
        [DllImport("user32.dll")] static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint access);
        [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr desktop);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        static extern bool GetUserObjectInformation(IntPtr handle, int index, StringBuilder info, int length, out int needed);
    }
}
