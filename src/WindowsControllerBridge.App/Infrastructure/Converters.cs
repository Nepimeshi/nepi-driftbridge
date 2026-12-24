using System.Globalization;
using System.Windows;
using System.Windows.Data;
using System.Windows.Media;
using WindowsControllerBridge.Core.Models;

namespace WindowsControllerBridge.App.Infrastructure;

public sealed class BoolToVisibilityConverter : IValueConverter
{
    public bool Invert { get; set; }

    public object Convert(object value, Type targetType, object parameter, CultureInfo culture)
    {
        var flag = value is bool b && b;
        if (Invert) flag = !flag;
        return flag ? Visibility.Visible : Visibility.Collapsed;
    }

    public object ConvertBack(object value, Type targetType, object parameter, CultureInfo culture)
    {
        var visible = value is Visibility v && v == Visibility.Visible;
        return Invert ? !visible : visible;
    }
}

public sealed class EqualityToVisibilityConverter : IValueConverter
{
    public object Convert(object value, Type targetType, object parameter, CultureInfo culture)
    {
        return string.Equals(value?.ToString(), parameter?.ToString(), StringComparison.OrdinalIgnoreCase)
            ? Visibility.Visible
            : Visibility.Collapsed;
    }

    public object ConvertBack(object value, Type targetType, object parameter, CultureInfo culture)
        => Binding.DoNothing;
}

public sealed class PipelineStageToBrushConverter : IValueConverter
{
    private static readonly Brush IdleBrush = new SolidColorBrush(Color.FromRgb(0x33, 0x41, 0x55));
    private static readonly Brush PendingBrush = new SolidColorBrush(Color.FromRgb(0x47, 0x55, 0x69));
    private static readonly Brush ActiveBrush = new SolidColorBrush(Color.FromRgb(0x06, 0xB6, 0xD4));
    private static readonly Brush SucceededBrush = new SolidColorBrush(Color.FromRgb(0x10, 0xB9, 0x81));
    private static readonly Brush FailedBrush = new SolidColorBrush(Color.FromRgb(0xEF, 0x44, 0x44));

    public object Convert(object value, Type targetType, object parameter, CultureInfo culture)
    {
        return value is PipelineStageState state
            ? state switch
            {
                PipelineStageState.Pending => PendingBrush,
                PipelineStageState.Active => ActiveBrush,
                PipelineStageState.Succeeded => SucceededBrush,
                PipelineStageState.Failed => FailedBrush,
                _ => IdleBrush,
            }
            : IdleBrush;
    }

    public object ConvertBack(object value, Type targetType, object parameter, CultureInfo culture)
        => Binding.DoNothing;
}

public sealed class PipelineStageToTextConverter : IValueConverter
{
    public object Convert(object value, Type targetType, object parameter, CultureInfo culture)
    {
        return value is PipelineStageState state
            ? state switch
            {
                PipelineStageState.Pending => "Queued",
                PipelineStageState.Active => "Running",
                PipelineStageState.Succeeded => "OK",
                PipelineStageState.Failed => "Failed",
                _ => "Idle",
            }
            : "Idle";
    }

    public object ConvertBack(object value, Type targetType, object parameter, CultureInfo culture)
        => Binding.DoNothing;
}

public sealed class LifecycleToBrushConverter : IValueConverter
{
    private static readonly Brush StoppedBrush = new SolidColorBrush(Color.FromRgb(0x64, 0x74, 0x8B));
    private static readonly Brush InitBrush = new SolidColorBrush(Color.FromRgb(0x06, 0xB6, 0xD4));
    private static readonly Brush WarnBrush = new SolidColorBrush(Color.FromRgb(0xF5, 0x9E, 0x0B));
    private static readonly Brush ActiveBrush = new SolidColorBrush(Color.FromRgb(0x10, 0xB9, 0x81));
    private static readonly Brush ErrorBrush = new SolidColorBrush(Color.FromRgb(0xEF, 0x44, 0x44));

    public object Convert(object value, Type targetType, object parameter, CultureInfo culture)
    {
        return value is BridgeLifecycleState state
            ? state switch
            {
                BridgeLifecycleState.Initializing => InitBrush,
                BridgeLifecycleState.ControllerConnected => InitBrush,
                BridgeLifecycleState.VirtualControllerCreated => InitBrush,
                BridgeLifecycleState.OriginalControllerHidden => WarnBrush,
                BridgeLifecycleState.Active => ActiveBrush,
                BridgeLifecycleState.ErrorRecoveryRequired => ErrorBrush,
                _ => StoppedBrush,
            }
            : StoppedBrush;
    }

    public object ConvertBack(object value, Type targetType, object parameter, CultureInfo culture)
        => Binding.DoNothing;
}
