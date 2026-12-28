// FastViewer: the top "..." menu and the video "..." menu, with the items and order you pick
// (Settings > Buttons > "..." menus). Saved in settings.ini (topMenu=, videoMenu=), not in look files,
// so sharing a look never rearranges a friend's menus.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Controls.Primitives;

namespace FastViewer
{
    partial class ViewerWindow
    {
        class MenuChoice
        {
            public string Id, Name, Glyph;
            public int Group;
            public MenuChoice(string id, string name, string glyph, int group) { Id = id; Name = name; Glyph = glyph; Group = group; }
        }

        static readonly string[] TopGroups = { "File", "View" };
        static readonly MenuChoice[] TopChoices =
        {
            new MenuChoice("saveAs", "Save as", "", 0),
            new MenuChoice("copy", "Copy", "", 0),
            new MenuChoice("copyPath", "Copy file path", "", 0),
            new MenuChoice("showInFolder", "Show in folder", "", 0),
            new MenuChoice("delete", "Delete", "", 0),
            new MenuChoice("convert", "Convert to JPG / PNG", "\uE8AB", 0),
            new MenuChoice("rotate", "Rotate right", Glyph.RotateLeft, 1),
            new MenuChoice("rotateLeft", "Rotate left", Glyph.RotateLeft, 1),
            new MenuChoice("saveRotation", "Save rotation to file", "", 1),
            new MenuChoice("crop", "Crop", "", 1),
            new MenuChoice("mini", "Mini player", "", 1),
            new MenuChoice("pin", "Keep on top", "", 1),
            new MenuChoice("slideshow", "Slideshow", "", 1),
            new MenuChoice("shuffle", "Shuffle", "", 1),
            new MenuChoice("grid", "All files in folder", "", 1),
            new MenuChoice("info", "File info", "", 1),
        };
        static readonly MenuChoice[] VideoChoices =
        {
            new MenuChoice("speeds", "Speed", "\uEC49", 0),
            new MenuChoice("repeat", "Repeat", "", 1),
            new MenuChoice("copyFrame", "Copy frame", "", 1),
            new MenuChoice("saveFrame", "Save a frame", "", 1),
            new MenuChoice("frameBack", "Previous frame", "", 2),
            new MenuChoice("frameForward", "Next frame", "", 2),
            new MenuChoice("loopA", "Loop from here (A)", "", 2),
            new MenuChoice("loopB", "Loop until here (B)", "", 2),
            new MenuChoice("changeCover", "Change cover (music)", "", 3),
            new MenuChoice("subtitles", "Subtitles and captions", "\uE7F0", 3),
            new MenuChoice("trim", "Trim", "", 4),
            new MenuChoice("crop", "Crop", "", 4),
            new MenuChoice("compatible", "Make compatible copy", "", 4),
            new MenuChoice("smooth", "Make smoother", "\uEC4A", 4),
        };

        // Every item in the chosen order; hidden ones are kept in their place so switching them back on puts them there.
        List<string> topMenuOrder = TopChoices.Select(c => c.Id).ToList(), videoMenuOrder = VideoChoices.Select(c => c.Id).ToList();
        readonly HashSet<string> topMenuHidden = new HashSet<string>(), videoMenuHidden = new HashSet<string>();

        static MenuChoice[] ChoicesOf(bool video) { return video ? VideoChoices : TopChoices; }
        List<string> OrderOf(bool video) { return video ? videoMenuOrder : topMenuOrder; }
        HashSet<string> HiddenOf(bool video) { return video ? videoMenuHidden : topMenuHidden; }

        // settings.ini: ids in order, hidden ones with a "-" in front. Null = the default (no line written).
        string MenuLine(bool video)
        {
            var order = OrderOf(video);
            var hidden = HiddenOf(video);
            if (hidden.Count == 0 && order.SequenceEqual(ChoicesOf(video).Select(c => c.Id))) return null;
            return (video ? "videoMenu=" : "topMenu=") + string.Join(",", order.Select(id => hidden.Contains(id) ? "-" + id : id));
        }

        void LoadMenuLine(bool video, string value)
        {
            var known = ChoicesOf(video).Select(c => c.Id).ToList();
            var order = new List<string>();
            var hidden = HiddenOf(video);
            hidden.Clear();
            foreach (var raw in value.Split(new[] { ',' }, StringSplitOptions.RemoveEmptyEntries))
            {
                string token = raw.Trim(), id = token.TrimStart('-');
                if (!known.Contains(id) || order.Contains(id)) continue; // unknown or twice: left out
                order.Add(id);
                if (token.StartsWith("-")) hidden.Add(id);
            }
            foreach (var id in known) if (!order.Contains(id)) order.Add(id); // items added in a later version: at the end, shown
            if (video) videoMenuOrder = order; else topMenuOrder = order;
        }

        void ResetMenuLayout()
        {
            topMenuOrder = TopChoices.Select(c => c.Id).ToList();
            videoMenuOrder = VideoChoices.Select(c => c.Id).ToList();
            topMenuHidden.Clear();
            videoMenuHidden.Clear();
        }

        // The chosen items, in order. A line goes between groups; the top menu shows its "File"/"View" headings
        // as long as each group's items still sit together.
        List<Control> ChosenItems(bool video, Func<string, IEnumerable<Control>> make)
        {
            var choices = ChoicesOf(video).ToDictionary(c => c.Id);
            var hidden = HiddenOf(video);
            var parts = new List<Tuple<int, List<Control>>>();
            foreach (var id in OrderOf(video))
            {
                if (hidden.Contains(id)) continue;
                var made = make(id).Where(c => c != null).ToList();
                if (made.Count > 0) parts.Add(Tuple.Create(choices[id].Group, made));
            }
            var runs = new List<int>();
            foreach (var p in parts) if (runs.Count == 0 || runs[runs.Count - 1] != p.Item1) runs.Add(p.Item1);
            bool headings = !video && runs.Distinct().Count() == runs.Count;
            var items = new List<Control>();
            int last = -1;
            foreach (var p in parts)
            {
                if (p.Item1 != last)
                {
                    if (last != -1) items.Add(new Separator());
                    if (headings) items.Add(Heading(TopGroups[p.Item1]));
                    last = p.Item1;
                }
                items.AddRange(p.Item2);
            }
            return items;
        }

        IEnumerable<Control> TopMenuItem(string id)
        {
            switch (id)
            {
                case "saveAs": return One(Item("Save as", "", SaveAs, KeyOf("saveAs")));
                case "copy": return One(Item("Copy", "", CopyFile, KeyOf("copy")));
                case "copyPath": return One(Item("Copy file path", "", CopyPath, KeyOf("copyPath")));
                case "showInFolder": return One(Item("Show in folder", "", ShowInFolder, KeyOf("showInFolder")));
                case "delete": return One(Item("Delete", "", AskDelete, KeyOf("delete")));
                case "convert": return ConvertMenuItems();
                case "rotate": return One(Flipped(Item("Rotate right", Glyph.RotateLeft, Rotate, KeyOf("rotate")))); // (1.27.0: the Tabler rotate icon, mirrored)
                case "rotateLeft": return One(Item("Rotate left", Glyph.RotateLeft, RotateLeft, KeyOf("rotateLeft")));
                case "saveRotation": return One(Enabled(Item("Save rotation to file", "", SaveRotationToFile, KeyOf("saveRotation")), CanSaveRotation()));
                case "crop": return shown != null && shown.IsAudio ? new Control[0] : One(Item("Crop...", "", StartCrop, KeyOf("crop")));
                case "mini": return One(Item("Mini player", "", ToggleMini, KeyOf("mini")));
                case "pin": return One(Item("Keep on top", pinned ? "" : "", TogglePin, KeyOf("pin")));
                case "slideshow": return One(Item("Slideshow", "", ToggleSlideshow, KeyOf("slideshow")));
                case "shuffle": return One(Item("Shuffle", shuffled ? "" : "", ToggleShuffle, KeyOf("shuffle")));
                case "grid": return One(Item("All files in folder", "", OpenGrid, KeyOf("grid")));
                case "info": return One(Item("File info", "", ToggleInfo, KeyOf("info")));
            }
            return new Control[0];
        }

        IEnumerable<Control> VideoMenuItem(string id)
        {
            bool music = shown != null && shown.IsAudio; // no picture to save, step through or trim
            var none = new Control[0];
            switch (id)
            {
                case "speeds": return shown == null || !shown.IsVideo ? none : One(SpeedRow());
                case "repeat": return One(Item("Repeat", loop ? "" : null, ToggleLoop, KeyOf("repeat")));
                case "copyFrame": return music ? none : One(Item("Copy frame", "", CopyFrame, KeyOf("copyFrame")));
                case "saveFrame": return music ? none : One(Item("Save a frame", "", SaveFrame, KeyOf("saveFrame")));
                case "frameBack": return music ? none : One(Item("Previous frame", "", delegate { StepFrame(-1); }, KeyOf("frameBack")));
                case "frameForward": return music ? none : One(Item("Next frame", "", delegate { StepFrame(1); }, KeyOf("frameForward")));
                case "loopA": return WithLoopStop("loopA", Item("Loop from here (A)", "", SetLoopStart, KeyOf("loopA")));
                case "loopB": return WithLoopStop("loopB", Item("Loop until here (B)", "", SetLoopEnd, KeyOf("loopB")));
                case "changeCover": return music ? One(Item("Change cover...", "", ChangeCover)) : none;
                case "trim": return music ? none : One(Item("Trim...", "", StartTrim, KeyOf("trim")));
                case "crop": return music ? none : One(Item("Crop...", "", StartCrop, KeyOf("crop")));
                case "compatible": return music ? none : One(Item("Make compatible copy...", "", MakeCompatibleCopy, KeyOf("compatible")));
                case "smooth": return SmoothMenuItems();
                case "subtitles": return SubtitleMenuItem(id);
            }
            return none;
        }

        // "Stop A-B loop" follows whichever loop item comes last in the menu, while a loop is set.
        IEnumerable<Control> WithLoopStop(string id, MenuItem item)
        {
            var list = new List<Control> { item };
            if (loopA == null && loopB == null) return list;
            string lastLoop = videoMenuOrder.LastOrDefault(x => (x == "loopA" || x == "loopB") && !videoMenuHidden.Contains(x));
            if (lastLoop == id) list.Add(Item("Stop A-B loop", "", ClearLoop, KeyOf("loopStop")));
            return list;
        }

        static IEnumerable<Control> One(Control c) { return new[] { c }; }

        // An item that opens a smaller menu beside it (SideMenu.cs keeps that menu open while you reach for it).
        static MenuItem SubItem(string header, string glyph, Action unused, string shortcut = null)
        {
            var mi = new SideMenuItem { Header = header, InputGestureText = shortcut ?? "" };
            if (glyph != null) mi.Icon = new Glyph { Code = glyph, Size = 16 };
            return mi;
        }

        static MenuItem WithSub(MenuItem parent, IEnumerable<Control> children)
        {
            foreach (var c in children) if (c != null) parent.Items.Add(c);
            return parent;
        }

        // The video menu's speed row (1.25.0): a slider that stops at each speed from 0.25x to 5x, and the speed
        // itself on a small button that goes back to 1x. The menu stays open while it's used.
        Control SpeedRow()
        {
            int normal = Array.IndexOf(AllSpeeds, 1.0), at = 0;
            for (int i = 1; i < AllSpeeds.Length; i++) if (Math.Abs(AllSpeeds[i] - speed) < Math.Abs(AllSpeeds[at] - speed)) at = i;
            var label = new TextBlock { Text = "Speed", VerticalAlignment = VerticalAlignment.Center };
            var slider = new Slider
            {
                Minimum = 0, Maximum = AllSpeeds.Length - 1, Value = at, IsSnapToTickEnabled = true, TickFrequency = 1, SmallChange = 1, LargeChange = 1,
                MinWidth = 150, Margin = new Thickness(14, 0, 10, 0)
            };
            slider.SetResourceReference(StyleProperty, "FluentSlider");
            System.Windows.Automation.AutomationProperties.SetName(slider, "Playback speed");
            var value = new Button { Content = SpeedText(AllSpeeds[at]), MinWidth = 54, Height = 26, Padding = new Thickness(8, 0, 8, 0), FontSize = 12, Focusable = false };
            value.SetResourceReference(StyleProperty, "Filled");
            System.Windows.Automation.AutomationProperties.SetName(value, "Back to normal speed");
            if (showTips) value.ToolTip = "Back to normal speed (1x)";
            var grid = new Grid();
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            grid.ColumnDefinitions.Add(new ColumnDefinition());
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            Grid.SetColumn(slider, 1);
            Grid.SetColumn(value, 2);
            grid.Children.Add(label);
            grid.Children.Add(slider);
            grid.Children.Add(value);
            var row = new MenuItem { Header = grid, StaysOpenOnClick = true, Icon = new Glyph { Code = "", Size = 16 } };
            System.Windows.Automation.AutomationProperties.SetName(row, "Speed");
            Action<double> move = by => slider.Value = Math.Max(0, Math.Min(AllSpeeds.Length - 1, Math.Round(slider.Value) + by));
            slider.ValueChanged += delegate
            {
                double s = AllSpeeds[(int)Math.Round(slider.Value)];
                if (Math.Abs(s - speed) > 0.001) SetSpeed(s);
                value.Content = SpeedText(s);
            };
            value.Click += delegate { slider.Value = normal; };
            row.PreviewMouseWheel += delegate(object o, MouseWheelEventArgs e) { move(e.Delta > 0 ? 1 : -1); e.Handled = true; };
            row.PreviewKeyDown += delegate(object o, KeyEventArgs e)
            {
                if (e.Key == Key.Left || e.Key == Key.Right) { move(e.Key == Key.Right ? 1 : -1); e.Handled = true; }
                else if (e.Key == Key.Enter || e.Key == Key.Space) { slider.Value = normal; e.Handled = true; }
            };
            return row;
        }

        void ShowMoreMenu()
        {
            var items = ChosenItems(false, TopMenuItem);
            items.AddRange(HiddenButtonItems(false)); // buttons switched off in Settings > Buttons
            if (items.Count > 0) items.Add(new Separator());
            items.Add(Item("Settings", "", OpenSettings, KeyOf("settings"))); // always there: the way back to this choice
            ShowMenu("MoreBtn", PlacementMode.Bottom, items.ToArray());
        }

        void ShowVideoMenu()
        {
            var items = ChosenItems(true, VideoMenuItem);
            var hiddenButtons = HiddenButtonItems(true);
            if (items.Count == 0 && hiddenButtons.Count == 0) items.Add(Enabled(Item("Choose what's here in Settings > Buttons", null, OpenSettings), true));
            items.AddRange(hiddenButtons);
            ShowMenu("VideoMoreBtn", PlacementMode.Top, items.ToArray());
        }

        // ---------------------------------------------------------------- right-click on the photo or video (1.32.0)
        // A menu at the mouse with what the "..." menus hold, in the order and with the items picked in Settings > Buttons.
        // A photo: the top menu. A video or song: the video menu first (what's wanted most while watching), then the top
        // menu's File and View parts as smaller menus beside it, so the menu never gets taller than the screen.
        // Only a plain right-click opens it: never while the left button is down (a hold for 2x, panning a zoomed picture,
        // moving the mini player), while trimming or cropping (their own bars), in the grid or Settings.

        bool stageRightDown;        // the right button went down on the photo/video (a press that started elsewhere opens nothing)
        internal string lastStageMenu; // tests: what the last right-click menu held ("" = it didn't open)

        void OnStageRightDown(object sender, MouseButtonEventArgs e)
        {
            stageRightDown = StageMenuAllowed();
        }

        void OnStageRightUp(object sender, MouseButtonEventArgs e)
        {
            bool pressedHere = stageRightDown;
            stageRightDown = false;
            if (!pressedHere || !StageMenuAllowed()) { lastStageMenu = ""; return; }
            e.Handled = true;
            ShowStageMenu();
        }

        bool StageMenuAllowed()
        {
            if (CurrentFile == null || shown == null || trimming || cropping || settingsOpen || gridOpen || DialogOpen) return false;
            // Anything the left button is busy with comes first: a hold for 2x, a press that may become one, panning, the mini player's move.
            bool leftDown = holdTestPressed || (huntTest ? false : Mouse.LeftButton == MouseButtonState.Pressed);
            return !leftDown && !holding && !holdPending && !panning && !miniPressed;
        }

        void ShowStageMenu()
        {
            var s = shown;
            bool media = s != null && s.IsVideo && !s.Failed;
            var items = new List<Control>();
            if (!media)
            {
                items.AddRange(ChosenItems(false, TopMenuItem));
                items.AddRange(HiddenButtonItems(false));
            }
            else
            {
                items.AddRange(ChosenItems(true, VideoMenuItem));
                items.AddRange(HiddenButtonItems(true));
                // Crop sits in both menus: once is enough.
                bool cropShown = !videoMenuHidden.Contains("crop") && !s.IsAudio;
                var sides = new List<Control>();
                for (int g = 0; g < TopGroups.Length; g++)
                {
                    int group = g;
                    var part = new List<Control>();
                    foreach (var id in topMenuOrder)
                    {
                        if (topMenuHidden.Contains(id) || (id == "crop" && cropShown)) continue;
                        var c = TopChoices.First(x => x.Id == id);
                        if (c.Group == group) part.AddRange(TopMenuItem(id).Where(x => x != null));
                    }
                    if (group == 1) part.AddRange(HiddenButtonItems(false)); // (Open, Fit, Full screen... when their buttons are off)
                    while (part.Count > 0 && part[0] is Separator) part.RemoveAt(0);
                    if (part.Count > 0) sides.Add(WithSub(SubItem(TopGroups[group], group == 0 ? "\uE8B7" : "\uE8B9", delegate { }), part));
                }
                if (sides.Count > 0)
                {
                    if (items.Count > 0) items.Add(new Separator());
                    items.AddRange(sides);
                }
            }
            if (items.Count > 0) items.Add(new Separator());
            items.Add(Item("Settings", "", OpenSettings, KeyOf("settings")));
            while (items.Count > 0 && items[0] is Separator) items.RemoveAt(0);

            var menu = new ContextMenu { PlacementTarget = stage, Placement = PlacementMode.MousePoint };
            foreach (var i in items) menu.Items.Add(i);
            lastStageMenu = DescribeMenu(menu.Items.OfType<Control>());
            if (huntMenuHook != null || (testRun && !testInFront)) { if (huntMenuHook != null) huntMenuHook(menu, null); return; } // tests: never a real menu on the screen (only a visible --front run shows it)
            openMenus++; // (the controls don't fade under it)
            menu.Closed += delegate { openMenus--; };
            menu.IsOpen = true;
        }

        // Tests: a menu as text, "Item | Item | -- | Side > [A | B]".
        static string DescribeMenu(IEnumerable<Control> items)
        {
            var parts = new List<string>();
            foreach (var c in items)
            {
                if (c is Separator) { parts.Add("--"); continue; }
                var mi = c as MenuItem;
                if (mi == null) continue;
                string head = mi.Header as string;
                if (head == null) head = FindAll<TextBlock>(mi).Select(t => t.Text).FirstOrDefault() ?? "(row)";
                if (mi.Items.Count > 0) head += " > [" + DescribeMenu(mi.Items.OfType<Control>()) + "]";
                parts.Add(head);
            }
            return string.Join(" | ", parts);
        }

        // ---------------------------------------------------------------- Settings > Buttons > "..." menus

        StackPanel menuRows;

        void AddMenuSettings()
        {
            AddSubheading("\"...\" menus");
            AddCard("", "Choose and order the menu items",
                "Switch items off to keep the menus short, and move them up or down. Switched-off items keep their keyboard shortcuts. " +
                "Settings always stays at the bottom of the top menu. This isn't part of a look, so sharing a look never changes someone's menus.", null);
            menuRows = new StackPanel();
            settingsPage.Children.Add(menuRows);
            BuildMenuRows();
            var reset = new Button { Content = "Reset", MinWidth = 120, Height = 32 };
            reset.SetResourceReference(StyleProperty, "Filled");
            reset.Click += delegate { ResetMenuLayout(); SaveSettings(); BuildMenuRows(); };
            AddCard("", "Reset the menus", "All items back, in the usual order.", reset);
            settingsRefresh.Add(BuildMenuRows); // another window changed them
        }

        void BuildMenuRows()
        {
            if (menuRows == null) return;
            menuRows.Children.Clear();
            foreach (var video in new[] { false, true })
            {
                var t = new TextBlock { Text = video ? "Video \"...\" menu" : "Top \"...\" menu", FontSize = 13, Margin = new Thickness(2, 10, 0, 6) };
                t.SetResourceReference(TextBlock.ForegroundProperty, "TextSecondary");
                menuRows.Children.Add(t);
                var order = OrderOf(video);
                var hidden = HiddenOf(video);
                var choices = ChoicesOf(video).ToDictionary(c => c.Id);
                for (int i = 0; i < order.Count; i++)
                {
                    string id = order[i];
                    bool vid = video;
                    int at = i;
                    var c = choices[id];
                    var controls = new StackPanel { Orientation = Orientation.Horizontal };
                    controls.Children.Add(MoveButton("", "Move " + c.Name + " up", at > 0, delegate { MoveMenuItem(vid, at, -1); }));
                    controls.Children.Add(MoveButton("", "Move " + c.Name + " down", at < order.Count - 1, delegate { MoveMenuItem(vid, at, 1); }));
                    // (not Toggle(): that one stays in settingsRefresh, and these rows are rebuilt from it)
                    var toggle = new CheckBox { Style = (Style)Application.Current.Resources["ToggleSwitch"], IsChecked = !hidden.Contains(id) };
                    toggle.Click += delegate { if (toggle.IsChecked == true) HiddenOf(vid).Remove(id); else HiddenOf(vid).Add(id); SaveSettings(); };
                    toggle.Margin = new Thickness(12, 0, 0, 0);
                    System.Windows.Automation.AutomationProperties.SetName(toggle, "Show " + c.Name + " in the " + (vid ? "video" : "top") + " menu");
                    controls.Children.Add(toggle);
                    var card = AddCard(c.Glyph, c.Name, null, controls);
                    if (id == "rotate") FlipCardIcon(card); // the same mirrored arrow as in the menu itself
                    settingsPage.Children.Remove(card); // AddCard puts it on the page: it belongs in this list
                    card.Margin = new Thickness(card.Margin.Left, 0, card.Margin.Right, 2);
                    menuRows.Children.Add(card);
                }
            }
            MakeKeyboardReachable(menuRows);
        }

        Button MoveButton(string glyph, string name, bool enabled, Action action)
        {
            var b = new Button { Content = new Glyph { Code = glyph, Size = 12 }, Width = 32, Height = 32, Padding = new Thickness(0), Margin = new Thickness(2, 0, 0, 0), IsEnabled = enabled, ToolTip = name };
            b.SetResourceReference(StyleProperty, "Subtle");
            System.Windows.Automation.AutomationProperties.SetName(b, name);
            b.Click += delegate { action(); };
            return b;
        }

        internal void MoveMenuItem(bool video, int index, int by)
        {
            var order = OrderOf(video);
            int to = index + by;
            if (index < 0 || index >= order.Count || to < 0 || to >= order.Count) return;
            var id = order[index];
            order.RemoveAt(index);
            order.Insert(to, id);
            SaveSettings();
            BuildMenuRows();
            // Keep the keyboard on the same item's button, so pressing again keeps moving it.
            int row = 1 + (video ? TopChoices.Length + 1 : 0) + to;
            if (menuRows != null && row < menuRows.Children.Count)
            {
                var card = menuRows.Children[row] as FrameworkElement;
                var btn = card == null ? null : FindAll<Button>(card).Skip(by < 0 ? 0 : 1).FirstOrDefault();
                if (btn != null && btn.IsEnabled) btn.Focus();
            }
        }
    }
}
