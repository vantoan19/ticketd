// Stands in for the person's other work and reports what it did not do itself. It never records what a
// person types: the hooks read only the "injected" flag and the marker of an event, never the key.
// Output is one JSON object per line. C# 5, because it is built with the .NET Framework compiler.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Globalization;
using System.IO;
using System.Media;
using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Text;
using System.Threading;
using System.Windows.Forms;

static class Native
{
    public delegate void WinEvent(IntPtr hook, uint ev, IntPtr window, int obj, int child, uint thread, uint time);
    public delegate IntPtr LowLevel(int code, IntPtr w, IntPtr l);

    [StructLayout(LayoutKind.Sequential)]
    public struct Mouse { public int dx; public int dy; public uint data; public uint flags; public uint time; public IntPtr extra; }
    [StructLayout(LayoutKind.Sequential)]
    public struct Key { public ushort vk; public ushort scan; public uint flags; public uint time; public IntPtr extra; }
    [StructLayout(LayoutKind.Explicit)]
    public struct Union { [FieldOffset(0)] public Mouse mouse; [FieldOffset(0)] public Key key; }
    [StructLayout(LayoutKind.Sequential)]
    public struct Input { public uint type; public Union u; }

    [DllImport("user32.dll")] public static extern IntPtr SetWinEventHook(uint min, uint max, IntPtr module, WinEvent callback, uint pid, uint thread, uint flags);
    [DllImport("user32.dll")] public static extern IntPtr SetWindowsHookEx(int id, LowLevel callback, IntPtr module, uint thread);
    [DllImport("user32.dll")] public static extern IntPtr CallNextHookEx(IntPtr hook, int code, IntPtr w, IntPtr l);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr GetModuleHandle(string name);
    [DllImport("kernel32.dll")] public static extern IntPtr OpenThread(uint access, bool inherit, uint thread);
    [DllImport("kernel32.dll")] public static extern uint GetProcessIdOfThread(IntPtr thread);
    [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr handle);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr window, StringBuilder name, int size);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr window, uint flags);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool RegisterShellHookWindow(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern uint RegisterWindowMessage(string name);
    [DllImport("user32.dll")] public static extern IntPtr GetShellWindow();
    [DllImport("user32.dll")] public static extern uint GetClipboardSequenceNumber();
    [DllImport("user32.dll")] public static extern IntPtr GetClipboardOwner();
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern uint SendInput(uint count, Input[] inputs, int size);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out Point point);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string className, string title);
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr window, int message, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool FlashWindow(IntPtr window, bool invert);
    [DllImport("dwmapi.dll")] public static extern int DwmFlush();
}

// Audio sessions of the default output device. Reads only.
static class Sound
{
    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class Enumerator { }
    [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IDevices { int a(); [PreserveSig] int GetDefaultAudioEndpoint(int flow, int role, out IDevice device); }
    [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IDevice { [PreserveSig] int Activate(ref Guid iid, int context, IntPtr parameters, [MarshalAs(UnmanagedType.IUnknown)] out object result); }
    [ComImport, Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IManager { int a(); int b(); [PreserveSig] int GetSessionEnumerator(out ISessions sessions); }
    [ComImport, Guid("E2F5BB11-0570-40CA-ACDD-3AA01277DEE8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface ISessions { [PreserveSig] int GetCount(out int count); [PreserveSig] int GetSession(int index, [MarshalAs(UnmanagedType.IUnknown)] out object session); }
    [ComImport, Guid("bfb7ff88-7239-4fc9-8fa2-07c950be9c6d"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IControl { int a(); int b(); int c(); int d(); int e(); int f(); int g(); int h(); int i(); int j(); int k(); [PreserveSig] int GetProcessId(out uint pid); }
    [ComImport, Guid("C02216F6-8C67-4B5B-9D00-D008E73E0064"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMeter { [PreserveSig] int GetPeakValue(out float peak); }

    // The loudest session of each process right now, or null when there is no output device.
    public static Dictionary<uint, float> Sessions()
    {
        object enumerator = new Enumerator();
        IDevice device;
        ((IDevices)enumerator).GetDefaultAudioEndpoint(0, 1, out device);
        Marshal.ReleaseComObject(enumerator);
        if (device == null) return null;
        Guid iid = typeof(IManager).GUID;
        object manager;
        device.Activate(ref iid, 23, IntPtr.Zero, out manager);
        ISessions sessions;
        ((IManager)manager).GetSessionEnumerator(out sessions);
        int count;
        sessions.GetCount(out count);
        Dictionary<uint, float> result = new Dictionary<uint, float>();
        for (int index = 0; index < count; index++)
        {
            object session;
            sessions.GetSession(index, out session);
            uint pid;
            ((IControl)session).GetProcessId(out pid);
            float peak;
            ((IMeter)session).GetPeakValue(out peak);
            if (!result.ContainsKey(pid) || result[pid] < peak) result[pid] = peak;
            Marshal.ReleaseComObject(session);
        }
        Marshal.ReleaseComObject(sessions);
        Marshal.ReleaseComObject(manager);
        Marshal.ReleaseComObject(device);
        return result;
    }
}

static class Output
{
    static readonly TextWriter Writer = new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false));

    public static string Json(object value)
    {
        if (value is bool) return (bool)value ? "true" : "false";
        string text = value as string;
        if (text == null) return Convert.ToString(value, CultureInfo.InvariantCulture);
        StringBuilder result = new StringBuilder("\"");
        foreach (char c in text)
        {
            if (c == '"' || c == '\\') result.Append('\\').Append(c);
            else if (c < ' ') result.AppendFormat("\\u{0:x4}", (int)c);
            else result.Append(c);
        }
        return result.Append('"').ToString();
    }

    public static string Line(string kind, params object[] pairs)
    {
        StringBuilder line = new StringBuilder("{\"kind\":" + Json(kind));
        for (int i = 0; i < pairs.Length; i += 2) line.Append(',').Append(Json(pairs[i])).Append(':').Append(Json(pairs[i + 1]));
        return line.Append('}').ToString();
    }

    public static void Write(string kind, params object[] pairs)
    {
        Writer.WriteLine(Line(kind, pairs));
        Writer.Flush();
    }

    public static string Now()
    {
        return DateTime.UtcNow.ToString("o", CultureInfo.InvariantCulture);
    }
}

// Everything that only reads: windows in front and shown, taskbar flashes, the clipboard counter, sounds.
class Watch : NativeWindow
{
    readonly Dictionary<uint, string> names = new Dictionary<uint, string>();
    readonly Dictionary<uint, float> sounds = new Dictionary<uint, float>();
    readonly uint self = (uint)Process.GetCurrentProcess().Id;
    Native.WinEvent onEvent;
    uint shellMessage;
    public uint Clipboard;
    public IntPtr Wanted;

    public void Start()
    {
        // A handle that is never shown: the shell sends its flash messages to a window.
        CreateHandle(new CreateParams());
        shellMessage = Native.RegisterWindowMessage("SHELLHOOK");
        if (Native.GetShellWindow() == IntPtr.Zero || !Native.RegisterShellHookWindow(Handle))
            NotSeen("taskbar flashes and notifications: no Windows shell to report them");
        onEvent = OnEvent;
        foreach (uint ev in new uint[] { 3, 0x8002, 0x8018 })
            if (Native.SetWinEventHook(ev, ev, IntPtr.Zero, onEvent, 0, 0, 0) == IntPtr.Zero)
                throw new InvalidOperationException("Windows refused a window event hook.");
        Clipboard = Native.GetClipboardSequenceNumber();
        Dictionary<uint, float> now = Sound.Sessions();
        if (now == null) NotSeen("sound: this computer has no audio output device");
        else foreach (KeyValuePair<uint, float> session in now) sounds[session.Key] = 0;
        NotSeen("sound on output devices other than the default one, and sounds shorter than the 100 ms between two looks");
        NotSeen("notifications without a toast window of the shell: do not disturb, or added silently to the notification centre");
        NotSeen("the secure desktop: User Account Control prompts and the lock screen");
    }

    public static void NotSeen(string what)
    {
        Output.Write("notSeen", "what", what);
    }

    public void Report(string kind, uint pid, params object[] more)
    {
        List<object> pairs = new List<object>(new object[] { "t", Output.Now(), "pid", pid, "name", Name(pid) });
        pairs.AddRange(more);
        Output.Write(kind, pairs.ToArray());
    }

    string Name(uint pid)
    {
        string name;
        // Process 0 owns the system sounds, and stands for a clipboard without an owner.
        if (pid == 0) return "system";
        if (names.TryGetValue(pid, out name)) return name;
        try { name = Process.GetProcessById((int)pid).ProcessName; }
        catch (ArgumentException) { return "unknown"; }
        catch (InvalidOperationException) { return "unknown"; }
        names[pid] = name;
        return name;
    }

    static uint Owner(IntPtr window, uint thread)
    {
        uint pid;
        if (Native.GetWindowThreadProcessId(window, out pid) != 0) return pid;
        // The window is gone already. The thread that made it usually is not.
        IntPtr handle = Native.OpenThread(0x0800, false, thread);
        if (handle == IntPtr.Zero) return 0;
        pid = Native.GetProcessIdOfThread(handle);
        Native.CloseHandle(handle);
        return pid;
    }

    void OnEvent(IntPtr hook, uint ev, IntPtr window, int obj, int child, uint thread, uint time)
    {
        if (window == IntPtr.Zero || obj != 0 || child != 0) return;
        bool gone = !Native.IsWindow(window);
        // Controls inside a window are not new windows. A window that is gone can't be told apart.
        if (ev != 3 && !gone && Native.GetAncestor(window, 2) != window) return;
        uint pid = Owner(window, thread);
        if (ev == 3)
        {
            Report("front", pid, "wanted", window == Wanted);
            return;
        }
        if (pid == self) return;
        StringBuilder type = new StringBuilder(256);
        Native.GetClassName(window, type, type.Capacity);
        // Windows shows toasts in this process.
        Report(Name(pid) == "ShellExperienceHost" ? "notification" : "window", pid, "class", type.ToString(), "gone", gone);
    }

    protected override void WndProc(ref Message m)
    {
        if (shellMessage != 0 && m.Msg == shellMessage && m.WParam.ToInt64() == 0x8006)
        {
            uint pid;
            Native.GetWindowThreadProcessId(m.LParam, out pid);
            if (pid != self) Report("flash", pid);
        }
        base.WndProc(ref m);
    }

    public void Poll()
    {
        uint now = Native.GetClipboardSequenceNumber();
        if (now != Clipboard)
        {
            Clipboard = now;
            uint pid;
            Native.GetWindowThreadProcessId(Native.GetClipboardOwner(), out pid);
            Report("clipboard", pid);
        }
        Dictionary<uint, float> current = Sound.Sessions();
        if (current == null) return;
        foreach (KeyValuePair<uint, float> session in current)
        {
            float loudest;
            bool isNew = !sounds.TryGetValue(session.Key, out loudest);
            // Again only when clearly louder, so one sound is not a hundred lines.
            if (!isNew && session.Value <= loudest * 1.5f + 0.0001f) continue;
            sounds[session.Key] = session.Value;
            Report("sound", session.Key, "new", isNew, "peak", session.Value);
        }
    }
}

// Counts keys and pointer events that do not carry this program's marker.
class Hooks
{
    public static readonly IntPtr Marker = new IntPtr(0x7D0C4E7);
    int keys, pointer;
    string firstKey, firstPointer;
    Native.LowLevel onKey, onMouse;

    public static bool IsOwn(bool injected, IntPtr extra)
    {
        return injected && extra == Marker;
    }

    public void Start()
    {
        IntPtr module = Native.GetModuleHandle(null);
        onKey = delegate(int code, IntPtr w, IntPtr l)
        {
            if (code >= 0 && !IsOwn((Marshal.ReadInt32(l, 8) & 0x10) != 0, Marshal.ReadIntPtr(l, 16)))
            {
                if (keys++ == 0) firstKey = Output.Now();
            }
            return Native.CallNextHookEx(IntPtr.Zero, code, w, l);
        };
        onMouse = delegate(int code, IntPtr w, IntPtr l)
        {
            if (code >= 0 && !IsOwn((Marshal.ReadInt32(l, 12) & 1) != 0, Marshal.ReadIntPtr(l, 24))) Pointer();
            return Native.CallNextHookEx(IntPtr.Zero, code, w, l);
        };
        if (Native.SetWindowsHookEx(13, onKey, module, 0) == IntPtr.Zero || Native.SetWindowsHookEx(14, onMouse, module, 0) == IntPtr.Zero)
            throw new InvalidOperationException("Windows refused a keyboard or pointer hook.");
    }

    public void Pointer()
    {
        if (pointer++ == 0) firstPointer = Output.Now();
    }

    public void Flush()
    {
        if (keys > 0) Output.Write("keys", "t", firstKey, "count", keys);
        if (pointer > 0) Output.Write("pointer", "t", firstPointer, "count", pointer);
        keys = 0;
        pointer = 0;
    }

    static void Send(Native.Input input)
    {
        Native.SendInput(1, new Native.Input[] { input }, Marshal.SizeOf(typeof(Native.Input)));
    }

    public static void SendKey(ushort vk, ushort scan, uint flags, IntPtr extra)
    {
        Native.Input input = new Native.Input();
        input.type = 1;
        input.u.key.vk = vk;
        input.u.key.scan = scan;
        input.u.key.flags = flags;
        input.u.key.extra = extra;
        Send(input);
    }

    public static void SendMouse(int x, int y, uint flags, IntPtr extra)
    {
        Native.Input input = new Native.Input();
        input.u.mouse.dx = x;
        input.u.mouse.dy = y;
        input.u.mouse.flags = flags;
        input.u.mouse.extra = extra;
        Send(input);
    }

    // Windows lets the process that sent the last input take the front. A move by nothing is enough.
    public static void TakeFront(IntPtr window)
    {
        SendMouse(0, 0, 1, Marker);
        Native.SetForegroundWindow(window);
    }
}

// One of the two windows the program switches between, with its own text field.
class Page : Form
{
    public const string Title = "ticketd quiet test";
    public readonly TextBox Field;
    public string Text0 = "";
    public int Start0, Length0;
    public Action Painted, Typed;

    class Box : TextBox
    {
        public Action Char;
        protected override void WndProc(ref Message m)
        {
            base.WndProc(ref m);
            if (m.Msg == 0x0102 && Char != null) Char();
        }
    }

    public Page(string name)
    {
        Box box = new Box();
        box.Char = delegate { if (Typed != null) Typed(); };
        Field = box;
        Field.HideSelection = false;
        Field.SetBounds(20, 20, 440, 30);
        Field.Select(0, 0);
        Controls.Add(Field);
        ActiveControl = Field;
        Text = Title + " " + name;
        StartPosition = FormStartPosition.Manual;
        SetBounds(100, 100, 500, 200);
        BackColor = name == "A" ? Color.White : Color.LightSteelBlue;
    }

    // What this program expects the field to hold after its own change.
    public void Expect(string text, int start, int length)
    {
        Text0 = text;
        Start0 = start;
        Length0 = length;
    }

    public void ExpectInsert(string inserted)
    {
        Expect(Text0.Substring(0, Start0) + inserted + Text0.Substring(Start0 + Length0), Start0 + inserted.Length, 0);
    }

    protected override void OnActivated(EventArgs e)
    {
        base.OnActivated(e);
        Invalidate(true);
    }

    protected override void WndProc(ref Message m)
    {
        base.WndProc(ref m);
        if (m.Msg == 0x000F && Painted != null) Painted();
    }
}

// The person's stand-in: types, copies, pastes, selects, moves the pointer and switches windows.
class Work : ApplicationContext
{
    const string Known = "made up text for the quiet test ";
    readonly Watch watch = new Watch();
    readonly Hooks hooks = new Hooks();
    readonly Page[] pages = { new Page("A"), new Page("B") };
    readonly System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer();
    readonly Stopwatch run = new Stopwatch();
    readonly Stopwatch sample = new Stopwatch();
    readonly int seconds;
    volatile bool commandDone;
    int tick, typed, copies, current, misses;
    string pending;
    bool ready;
    Point pointer;

    public Work(int seconds)
    {
        this.seconds = seconds;
        foreach (Page page in pages)
        {
            Page own = page;
            own.Typed = delegate { Finish("typing", own); };
            own.Painted = delegate { Finish("switching", own); };
            own.FormClosed += delegate { Environment.Exit(3); };
        }
        Thread input = new Thread(delegate()
        {
            // "stop" says the other command ended. The end of the input without it says the caller is gone.
            if (Console.In.ReadLine() != "stop") Environment.Exit(3);
            commandDone = true;
            Console.In.ReadLine();
            Environment.Exit(3);
        });
        input.IsBackground = true;
        input.Start();
        pages[1].Show();
        pages[0].Show();
        Hooks.TakeFront(pages[0].Handle);
        timer.Interval = 100;
        timer.Tick += delegate { Step(); };
        timer.Start();
    }

    // Starts watching once its own windows have settled, so that opening them is not reported.
    void Begin()
    {
        watch.Wanted = pages[0].Handle;
        watch.Start();
        hooks.Start();
        if (!new WindowsPrincipal(WindowsIdentity.GetCurrent()).IsInRole(WindowsBuiltInRole.Administrator))
            Watch.NotSeen("keys and pointer while an administrator's window is in front");
        foreach (Page page in pages) page.Expect(page.Field.Text, page.Field.SelectionStart, page.Field.SelectionLength);
        Native.GetCursorPos(out pointer);
        ready = true;
        run.Start();
        Output.Write("ready");
    }

    void Finish(string of, Page page)
    {
        if (pending != of || page != pages[current]) return;
        pending = null;
        // Returns when the desktop compositor has taken the frame.
        Native.DwmFlush();
        Output.Write("sample", "of", of, "ms", sample.Elapsed.TotalMilliseconds);
    }

    void Step()
    {
        tick++;
        if (!ready)
        {
            if (tick == 10) Begin();
            return;
        }
        watch.Poll();
        hooks.Flush();
        Point now;
        Native.GetCursorPos(out now);
        // A program that places the pointer directly sends no input, so the hook can't see it.
        if (Math.Abs(now.X - pointer.X) > 2 || Math.Abs(now.Y - pointer.Y) > 2) hooks.Pointer();
        pointer = now;
        if (pending != null)
        {
            if (sample.ElapsedMilliseconds < 2000) return;
            // Never drawn: count the wait, so that the maximum shows it.
            Output.Write("sample", "of", pending, "ms", sample.Elapsed.TotalMilliseconds);
            pending = null;
        }
        Check();
        if (run.Elapsed.TotalSeconds >= seconds && commandDone)
        {
            hooks.Flush();
            Output.Write("done");
            Environment.Exit(0);
        }
        Page page = pages[current];
        if (Native.GetForegroundWindow() != page.Handle)
        {
            // Never type into someone else's window.
            Hooks.TakeFront(page.Handle);
            if (++misses == 5) watch.Report("front", ForegroundProcess(), "wanted", false);
            return;
        }
        misses = 0;
        MovePointer(page);
        if (tick % 5 == 0) Switch();
        else if (tick % 23 == 1) CopyAndPaste(page);
        else if (tick % 31 == 2) Select(page);
        else Type(page);
    }

    static uint ForegroundProcess()
    {
        uint pid;
        Native.GetWindowThreadProcessId(Native.GetForegroundWindow(), out pid);
        return pid;
    }

    // Reports that the field changed, never what it holds now.
    void Check()
    {
        foreach (Page page in pages)
        {
            TextBox field = page.Field;
            if (field.Text != page.Text0) Output.Write("text", "t", Output.Now());
            else if (field.SelectionStart != page.Start0 || field.SelectionLength != page.Length0) Output.Write("selection", "t", Output.Now());
            else continue;
            page.Expect(field.Text, field.SelectionStart, field.SelectionLength);
        }
    }

    void MovePointer(Page page)
    {
        Point target = page.PointToScreen(new Point(60 + tick % 7 * 40, 100 + tick % 3 * 20));
        Rectangle screen = SystemInformation.VirtualScreen;
        // Absolute moves count in 65536ths of the whole desktop. Move, on the virtual desktop.
        Hooks.SendMouse((int)Math.Ceiling((target.X - screen.X) * 65536.0 / screen.Width),
            (int)Math.Ceiling((target.Y - screen.Y) * 65536.0 / screen.Height), 0xC001, Hooks.Marker);
        pointer = target;
    }

    void Switch()
    {
        current = 1 - current;
        watch.Wanted = pages[current].Handle;
        pending = "switching";
        sample.Restart();
        Native.SetForegroundWindow(watch.Wanted);
    }

    void Type(Page page)
    {
        if (page.Text0.Length > 40)
        {
            page.Field.Clear();
            page.Expect("", 0, 0);
        }
        char letter = Known[typed++ % Known.Length];
        page.ExpectInsert(letter.ToString());
        pending = "typing";
        sample.Restart();
        // A Unicode key, down and up, so the keyboard layout does not matter.
        Hooks.SendKey(0, letter, 4, Hooks.Marker);
        Hooks.SendKey(0, letter, 6, Hooks.Marker);
    }

    void CopyAndPaste(Page page)
    {
        Check();
        watch.Poll();
        string value = "quiet-" + (++copies);
        try { Clipboard.SetText(value); }
        catch (ExternalException) { return; }
        watch.Clipboard = Native.GetClipboardSequenceNumber();
        if (page.Text0.Length > 30)
        {
            page.Field.Clear();
            page.Expect("", 0, 0);
        }
        page.Field.Paste();
        page.ExpectInsert(value);
    }

    void Select(Page page)
    {
        int length = Math.Min(3, page.Text0.Length);
        page.Field.Select(0, length);
        page.Expect(page.Text0, 0, length);
    }
}

// Causes one disturbance on purpose, to show that it is caught.
static class Provoke
{
    class Quiet : Form
    {
        protected override bool ShowWithoutActivation { get { return true; } }
    }

    static void Pump(int milliseconds)
    {
        Stopwatch time = Stopwatch.StartNew();
        while (time.ElapsedMilliseconds < milliseconds)
        {
            Application.DoEvents();
            Thread.Sleep(10);
        }
    }

    public static void Run(string what)
    {
        Pump(1000);
        if (what == "keys")
        {
            // Shift alone: seen by the hook, types nothing.
            Hooks.SendKey(0x10, 0, 0, IntPtr.Zero);
            Hooks.SendKey(0x10, 0, 2, IntPtr.Zero);
        }
        else if (what == "pointer")
        {
            Point now;
            Native.GetCursorPos(out now);
            Native.SetCursorPos(now.X + 40, now.Y + 40);
            Hooks.SendMouse(5, 5, 1, IntPtr.Zero);
        }
        else if (what == "selection")
        {
            foreach (string name in new string[] { "A", "B" })
            {
                IntPtr page = Native.FindWindowEx(IntPtr.Zero, IntPtr.Zero, null, Page.Title + " " + name);
                IntPtr field = Native.FindWindowEx(page, IntPtr.Zero, null, null);
                // EM_SETSEL: select everything, then nothing at the start, whichever differs.
                Native.SendMessage(field, 0xB1, IntPtr.Zero, new IntPtr(-1));
            }
        }
        else if (what == "clipboard") Clipboard.SetText("made-up foreign value");
        else if (what == "window")
        {
            using (Quiet window = new Quiet())
            {
                window.Show();
                window.Close();
            }
        }
        else if (what == "flash" || what == "focus")
        {
            using (Quiet window = new Quiet())
            {
                window.Show();
                Pump(300);
                if (what == "focus") Hooks.TakeFront(window.Handle);
                else for (int i = 0; i < 6; i++)
                {
                    Native.FlashWindow(window.Handle, true);
                    Pump(200);
                }
                Pump(300);
            }
        }
        else if (what == "sound")
        {
            using (SoundPlayer player = new SoundPlayer(Tone())) player.PlaySync();
        }
        else if (what == "notification")
        {
            using (NotifyIcon icon = new NotifyIcon())
            {
                icon.Icon = SystemIcons.Information;
                icon.Visible = true;
                icon.ShowBalloonTip(3000, Page.Title, "Made-up notification", ToolTipIcon.Info);
                Pump(4000);
            }
        }
        else throw new ArgumentException("Unknown disturbance: " + what);
        Pump(1000);
    }

    // One second of a soft 440 Hz tone as a WAV file in memory.
    static Stream Tone()
    {
        const int rate = 8000;
        MemoryStream stream = new MemoryStream();
        BinaryWriter wav = new BinaryWriter(stream);
        wav.Write(Encoding.ASCII.GetBytes("RIFF"));
        wav.Write(36 + rate * 2);
        wav.Write(Encoding.ASCII.GetBytes("WAVEfmt "));
        wav.Write(16);
        wav.Write((short)1);
        wav.Write((short)1);
        wav.Write(rate);
        wav.Write(rate * 2);
        wav.Write((short)2);
        wav.Write((short)16);
        wav.Write(Encoding.ASCII.GetBytes("data"));
        wav.Write(rate * 2);
        for (int i = 0; i < rate; i++) wav.Write((short)(3000 * Math.Sin(2 * Math.PI * 440 * i / rate)));
        stream.Position = 0;
        return stream;
    }
}

static class Program
{
    // Why the program must not touch this computer, or null when it may.
    public static string Refusal(string variable, string[] args)
    {
        if (variable == "1" && Array.IndexOf(args, "--i-am-a-test-computer") >= 0) return null;
        return "Refused: this program types, moves the pointer, changes the clipboard and takes the focus. "
            + "Run it only on a test computer or a hosted runner, with TICKETD_QUIET_TEST_COMPUTER=1 set and --i-am-a-test-computer given.";
    }

    static void Expect(bool holds, string what)
    {
        if (!holds) throw new InvalidOperationException("Self-check failed: " + what);
    }

    // Calls only functions that decide. Touches no window, input or clipboard.
    static void SelfCheck()
    {
        string[] flag = { "--i-am-a-test-computer" };
        Expect(Refusal(null, new string[0]) != null, "refused without both");
        Expect(Refusal("1", new string[0]) != null, "refused without the flag");
        Expect(Refusal(null, flag) != null, "refused without the variable");
        Expect(Refusal("0", flag) != null, "refused with another value");
        Expect(Refusal("1", flag) == null, "allowed with both");
        Expect(Hooks.IsOwn(true, Hooks.Marker), "own marked input");
        Expect(!Hooks.IsOwn(false, Hooks.Marker), "a real key is foreign");
        Expect(!Hooks.IsOwn(true, IntPtr.Zero), "another program's input is foreign");
        Expect(Marshal.SizeOf(typeof(Native.Input)) == (IntPtr.Size == 8 ? 40 : 28), "size of INPUT");
        Expect(Output.Line("a", "s", "q\"\\\n", "b", true, "n", 1.5) == "{\"kind\":\"a\",\"s\":\"q\\\"\\\\\\u000a\",\"b\":true,\"n\":1.5}", "JSON");
        Output.Write("done");
    }

    static void Fail(object error)
    {
        // Without this, Windows would show an error dialog.
        Console.Error.WriteLine(error);
        Environment.Exit(2);
    }

    [STAThread]
    static int Main(string[] args)
    {
        AppDomain.CurrentDomain.UnhandledException += delegate(object s, UnhandledExceptionEventArgs e) { Fail(e.ExceptionObject); };
        Application.ThreadException += delegate(object s, ThreadExceptionEventArgs e) { Fail(e.Exception); };
        try
        {
            string mode = args.Length > 0 ? args[0] : "";
            if (mode == "--self-check")
            {
                SelfCheck();
                return 0;
            }
            if (mode == "--watch-only")
            {
                Watch watch = new Watch();
                watch.Start();
                Watch.NotSeen("keys, pointer, selection and text: not watched with --watch-only");
                System.Windows.Forms.Timer poll = new System.Windows.Forms.Timer();
                Stopwatch time = Stopwatch.StartNew();
                int seconds = int.Parse(args[1], CultureInfo.InvariantCulture);
                poll.Interval = 100;
                poll.Tick += delegate
                {
                    watch.Poll();
                    if (time.Elapsed.TotalSeconds >= seconds) Application.ExitThread();
                };
                poll.Start();
                Output.Write("ready");
                Application.Run();
                Output.Write("done");
                return 0;
            }
            string refusal = Refusal(Environment.GetEnvironmentVariable("TICKETD_QUIET_TEST_COMPUTER"), args);
            if (refusal != null)
            {
                Console.Error.WriteLine(refusal);
                return 4;
            }
            Native.SetProcessDPIAware();
            if (mode == "--provoke") Provoke.Run(args[1]);
            else Application.Run(new Work(int.Parse(args[1], CultureInfo.InvariantCulture)));
            return 0;
        }
        catch (Exception error)
        {
            Fail(error);
            return 2;
        }
    }
}
