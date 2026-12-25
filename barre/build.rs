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
Windows.Win32.UI.WindowsAndMessaging.DestroyWindow
Windows.Win32.UI.WindowsAndMessaging.RegisterClassW
Windows.Win32.UI.WindowsAndMessaging.PostMessageW
Windows.Win32.UI.WindowsAndMessaging.HWND_MESSAGE
Windows.Win32.UI.WindowsAndMessaging.WM_APP
Windows.Win32.UI.WindowsAndMessaging.WM_TIMER
Windows.Win32.UI.WindowsAndMessaging.SetTimer
Windows.Win32.UI.WindowsAndMessaging.KillTimer
Windows.UI.Color
Windows.UI.Xaml.DependencyObject
Windows.UI.Xaml.DependencyProperty
Windows.UI.Xaml.UIElement
Windows.UI.Xaml.FrameworkElement
Windows.UI.Xaml.Media.XamlCompositionBrushBase
Windows.UI.Xaml.Media.Brush
Windows.UI.Xaml.Media.SolidColorBrush
Windows.UI.Xaml.Media.AcrylicBrush
Windows.UI.Xaml.Media.AcrylicBackgroundSource
Windows.UI.Xaml.Shapes.Shape
Windows.UI.Xaml.Shapes.Rectangle
Windows.UI.Xaml.Controls.Border
Windows.UI.Xaml.Controls.Panel
Windows.UI.Xaml.Controls.UIElementCollection
Windows.UI.Xaml.Media.Transform
Windows.UI.Xaml.Media.ScaleTransform
Windows.UI.Xaml.Thickness
Windows.UI.Xaml.CornerRadius
Windows.UI.Xaml.Visibility
Windows.UI.Xaml.RoutedEvent
Windows.UI.Xaml.RoutedEventArgs
Windows.UI.Xaml.Input.PointerEventHandler
Windows.UI.Xaml.Input.PointerRoutedEventArgs
Windows.UI.Input.PointerPoint
Windows.UI.Xaml.Media.VisualTreeHelper
Windows.UI.Xaml.Media.GeneralTransform
Windows.UI.Xaml.Media.CompositionTarget
Windows.UI.Xaml.Hosting.ElementCompositionPreview
Windows.UI.Composition.Compositor
Windows.UI.Composition.CompositionObject
Windows.UI.Composition.Visual
Windows.UI.Composition.ContainerVisual
Windows.UI.Composition.ShapeVisual
Windows.UI.Composition.VisualCollection
Windows.UI.Composition.CompositionShape
Windows.UI.Composition.CompositionShapeCollection
Windows.UI.Composition.CompositionSpriteShape
Windows.UI.Composition.CompositionGeometry
Windows.UI.Composition.CompositionRoundedRectangleGeometry
Windows.UI.Composition.CompositionBrush
Windows.UI.Composition.CompositionGradientBrush
Windows.UI.Composition.CompositionLinearGradientBrush
Windows.UI.Composition.CompositionRadialGradientBrush
Windows.UI.Composition.CompositionColorGradientStop
Windows.UI.Composition.CompositionColorGradientStopCollection
Windows.UI.Composition.CompositionMappingMode
Windows.Foundation.Point
Windows.Foundation.EventHandler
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
    // Une rotation n'a pas de type dans la bibliothèque des nombres ; rien ici ne s'en sert, seule sa taille compte.
    let text = std::fs::read_to_string(&out).unwrap().replace("windows_numerics::Quaternion", "windows_numerics::Vector4");
    std::fs::write(&out, text).unwrap();
}
