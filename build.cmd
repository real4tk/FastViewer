@echo off
rem Builds FastViewer.exe with the C# compiler that ships with Windows (.NET Framework 4.8).
cd /d "%~dp0"
set FW=%WINDIR%\Microsoft.NET\Framework64\v4.0.30319
"%FW%\csc.exe" /nologo /target:winexe /optimize+ /out:FastViewer.exe /win32icon:FastViewer.ico ^
  /r:"%FW%\WPF\PresentationCore.dll" ^
  /r:"%FW%\WPF\PresentationFramework.dll" ^
  /r:"%FW%\WPF\WindowsBase.dll" ^
  /r:"%FW%\System.Xaml.dll" ^
  /r:Microsoft.CSharp.dll /r:System.Drawing.dll /r:System.Web.Extensions.dll /r:System.Windows.Forms.dll ^
  /r:"%FW%\System.IO.Compression.dll" /r:"%FW%\System.IO.Compression.FileSystem.dll" ^
  /resource:Theme.xaml,FastViewer.Theme.xaml ^
  /resource:Window.xaml,FastViewer.Window.xaml ^
  /resource:Icons.Lines.xaml,FastViewer.Icons.Lines.xaml ^
  /resource:Looks.Photos.xaml,FastViewer.Looks.Photos.xaml ^
  /resource:Looks.Clean.xaml,FastViewer.Looks.Clean.xaml ^
  /resource:Looks.Glass.xaml,FastViewer.Looks.Glass.xaml ^
  /resource:Looks.Midnight.xaml,FastViewer.Looks.Midnight.xaml ^
  /resource:fonts\Inter-Regular.ttf,FastViewer.fonts.Inter-Regular.ttf ^
  /resource:fonts\Inter-SemiBold.ttf,FastViewer.fonts.Inter-SemiBold.ttf ^
  FastViewer.cs Settings.cs Mini.cs VideoInfo.cs AssemblyInfo.cs Playback.cs Convert.cs Extras.cs FeatureTest.cs Updates.cs Shortcuts.cs FolderWatch.cs Background.cs Thumbs.cs Gallery.cs Looks.cs Appearance.cs BugHunt.cs Motion.cs Animations.cs Trim.cs CustomLook.cs Audio.cs Taskbar.cs Rotations.cs GridSearch.cs Menus.cs Gif.cs Share.cs Crop.cs HuntCrop.cs Away.cs Addons.cs Tools.cs Subtitles.cs Captions.cs HuntAddons.cs Burn.cs Vocals.cs SideMenu.cs Tracks.cs SoundFix.cs SoundPlay.cs Welcome.cs Hunt127.cs Report.cs Translate.cs Hunt128.cs Parakeet.cs SubEditor.cs Loudness.cs Hold.cs TestSilence.cs Stretch.cs Hunt129.cs FramePath.cs Hunt130.cs Jam.cs Stats.cs Player.cs Hunt131.cs Speakers.cs TrimZoom.cs FileDialogs.cs Hunt132.cs Replace.cs Hunt1321.cs Hunt133.cs
