//! Les fonctions de Windows utilisées ici, tirées de leur description officielle.
const USED: &str = "
Windows.Win32.UI.Xaml.Diagnostics.IVisualTreeServiceCallback
Windows.Win32.UI.Xaml.Diagnostics.IVisualTreeServiceCallback2
Windows.Win32.UI.Xaml.Diagnostics.IVisualTreeService
Windows.Win32.UI.Xaml.Diagnostics.IVisualTreeService2
Windows.Win32.UI.Xaml.Diagnostics.IVisualTreeService3
Windows.Win32.UI.Xaml.Diagnostics.IXamlDiagnostics
Windows.Win32.UI.Xaml.Diagnostics.VisualElement
Windows.Win32.UI.Xaml.Diagnostics.ParentChildRelation
Windows.Win32.UI.Xaml.Diagnostics.VisualMutationType
Windows.Win32.UI.Xaml.Diagnostics.VisualElementState
Windows.Win32.UI.Xaml.Diagnostics.SourceInfo
Windows.Win32.UI.Xaml.Diagnostics.Remove
Windows.Win32.System.Com.IClassFactory
Windows.Win32.System.Ole.IObjectWithSite
Windows.Win32.Foundation.CLASS_E_CLASSNOTAVAILABLE
Windows.Win32.Foundation.CloseHandle
Windows.Win32.System.LibraryLoader.GetModuleHandleExW
Windows.Win32.System.LibraryLoader.GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
Windows.Win32.System.LibraryLoader.GET_MODULE_HANDLE_EX_FLAG_PIN
Windows.Win32.System.Threading.OpenProcess
Windows.Win32.System.Threading.PROCESS_SYNCHRONIZE
Windows.Win32.System.Threading.RegisterWaitForSingleObject
Windows.Win32.System.Threading.WT_EXECUTEONLYONCE
Windows.Win32.System.Threading.INFINITE
Windows.Win32.UI.WindowsAndMessaging.CreateWindowExW
Windows.Win32.UI.WindowsAndMessaging.DefWindowProcW
Windows.Win32.UI.WindowsAndMessaging.RegisterClassW
Windows.Win32.UI.WindowsAndMessaging.PostMessageW
Windows.Win32.UI.WindowsAndMessaging.HWND_MESSAGE
Windows.Win32.UI.WindowsAndMessaging.WM_APP
Windows.UI.Color
Windows.UI.Xaml.DependencyObject
Windows.UI.Xaml.UIElement
Windows.UI.Xaml.FrameworkElement
Windows.UI.Xaml.Media.XamlCompositionBrushBase
Windows.UI.Xaml.Media.Brush
Windows.UI.Xaml.Media.SolidColorBrush
Windows.UI.Xaml.Media.AcrylicBrush
Windows.UI.Xaml.Media.AcrylicBackgroundSource
Windows.UI.Xaml.Shapes.Shape
";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("liens.rs");
    let mut a: Vec<String> = ["--flat", "--implement", "--no-allow", "--out"].map(String::from).to_vec();
    a.push(out.display().to_string());
    a.push("--filter".into());
    a.extend(USED.split_whitespace().map(String::from));
    // Il signale les fonctions laissées de côté : c'est voulu.
    let _ = windows_bindgen::bindgen(a);
}
