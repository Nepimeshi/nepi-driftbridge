using System.Globalization;
using System.Windows;
using System.Windows.Media;
using WindowsControllerBridge.Core.Deadzone;
using WindowsControllerBridge.Core.Models;

namespace WindowsControllerBridge.App.Controls;

/// <summary>
/// Live vector joystick monitor rendering concentric rings, deadzone boundary
/// (radial circle or independent rectangle), optional raw physical input dot,
/// vector line, and corrected virtual output dot.
/// </summary>
public sealed class StickVisualizerControl : FrameworkElement
{
    public static readonly DependencyProperty XValueProperty =
        DependencyProperty.Register(nameof(XValue), typeof(short), typeof(StickVisualizerControl),
            new FrameworkPropertyMetadata((short)0, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty YValueProperty =
        DependencyProperty.Register(nameof(YValue), typeof(short), typeof(StickVisualizerControl),
            new FrameworkPropertyMetadata((short)0, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty SecondaryXValueProperty =
        DependencyProperty.Register(nameof(SecondaryXValue), typeof(short), typeof(StickVisualizerControl),
            new FrameworkPropertyMetadata((short)0, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty SecondaryYValueProperty =
        DependencyProperty.Register(nameof(SecondaryYValue), typeof(short), typeof(StickVisualizerControl),
            new FrameworkPropertyMetadata((short)0, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty ShowSecondaryDotProperty =
        DependencyProperty.Register(nameof(ShowSecondaryDot), typeof(bool), typeof(StickVisualizerControl),
            new FrameworkPropertyMetadata(false, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty DeadzonePercentProperty =
        DependencyProperty.Register(nameof(DeadzonePercent), typeof(double), typeof(StickVisualizerControl),
            new FrameworkPropertyMetadata(0.0, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty DeadzoneXPercentProperty =
        DependencyProperty.Register(nameof(DeadzoneXPercent), typeof(double), typeof(StickVisualizerControl),
            new FrameworkPropertyMetadata(0.0, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty DeadzoneYPercentProperty =
        DependencyProperty.Register(nameof(DeadzoneYPercent), typeof(double), typeof(StickVisualizerControl),
            new FrameworkPropertyMetadata(0.0, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty DeadzoneModeProperty =
        DependencyProperty.Register(nameof(DeadzoneMode), typeof(DeadzoneMode), typeof(StickVisualizerControl),
            new FrameworkPropertyMetadata(DeadzoneMode.Radial, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty DotBrushProperty =
        DependencyProperty.Register(nameof(DotBrush), typeof(Brush), typeof(StickVisualizerControl),
            new FrameworkPropertyMetadata(new SolidColorBrush(Color.FromRgb(0x06, 0xB6, 0xD4)),
                FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty LabelProperty =
        DependencyProperty.Register(nameof(Label), typeof(string), typeof(StickVisualizerControl),
            new FrameworkPropertyMetadata(string.Empty, FrameworkPropertyMetadataOptions.AffectsRender));

    public short XValue { get => (short)GetValue(XValueProperty); set => SetValue(XValueProperty, value); }
    public short YValue { get => (short)GetValue(YValueProperty); set => SetValue(YValueProperty, value); }
    public short SecondaryXValue { get => (short)GetValue(SecondaryXValueProperty); set => SetValue(SecondaryXValueProperty, value); }
    public short SecondaryYValue { get => (short)GetValue(SecondaryYValueProperty); set => SetValue(SecondaryYValueProperty, value); }
    public bool ShowSecondaryDot { get => (bool)GetValue(ShowSecondaryDotProperty); set => SetValue(ShowSecondaryDotProperty, value); }
    public double DeadzonePercent { get => (double)GetValue(DeadzonePercentProperty); set => SetValue(DeadzonePercentProperty, value); }
    public double DeadzoneXPercent { get => (double)GetValue(DeadzoneXPercentProperty); set => SetValue(DeadzoneXPercentProperty, value); }
    public double DeadzoneYPercent { get => (double)GetValue(DeadzoneYPercentProperty); set => SetValue(DeadzoneYPercentProperty, value); }
    public DeadzoneMode DeadzoneMode { get => (DeadzoneMode)GetValue(DeadzoneModeProperty); set => SetValue(DeadzoneModeProperty, value); }
    public Brush DotBrush { get => (Brush)GetValue(DotBrushProperty); set => SetValue(DotBrushProperty, value); }
    public string Label { get => (string)GetValue(LabelProperty); set => SetValue(LabelProperty, value); }

    private static readonly Brush PlotBackground = new SolidColorBrush(Color.FromRgb(0x0B, 0x11, 0x1D));
    private static readonly Brush DeadzoneFill = new SolidColorBrush(Color.FromArgb(0x30, 0xF5, 0x9E, 0x0B));
    private static readonly Pen OuterRingPen = new(new SolidColorBrush(Color.FromRgb(0x2B, 0x3B, 0x55)), 1.5);
    private static readonly Pen MidRingPen = new(new SolidColorBrush(Color.FromRgb(0x1C, 0x26, 0x38)), 1.0);
    private static readonly Pen CrosshairPen = new(new SolidColorBrush(Color.FromRgb(0x1E, 0x29, 0x3B)), 1.0);
    private static readonly Pen DeadzonePen = new(new SolidColorBrush(Color.FromArgb(0xCC, 0xF5, 0x9E, 0x0B)), 1.1)
    {
        DashStyle = new DashStyle([3, 3], 0),
    };
    private static readonly Brush SecondaryDotBrush = new SolidColorBrush(Color.FromArgb(0xE0, 0xF5, 0x9E, 0x0B));
    private static readonly Brush LabelBrush = new SolidColorBrush(Color.FromRgb(0x94, 0xA3, 0xB8));

    protected override void OnRender(DrawingContext dc)
    {
        base.OnRender(dc);

        var width = ActualWidth;
        var height = ActualHeight;
        if (width < 24 || height < 24)
        {
            return;
        }

        var padding = 10.0;
        var radius = Math.Max(8.0, (Math.Min(width, height) / 2.0) - padding);
        var center = new Point(width / 2.0, height / 2.0);

        dc.DrawEllipse(PlotBackground, OuterRingPen, center, radius, radius);
        dc.DrawEllipse(null, MidRingPen, center, radius * 0.5, radius * 0.5);

        dc.DrawLine(CrosshairPen, new Point(center.X - radius, center.Y), new Point(center.X + radius, center.Y));
        dc.DrawLine(CrosshairPen, new Point(center.X, center.Y - radius), new Point(center.X, center.Y + radius));

        if (DeadzoneMode == DeadzoneMode.Radial)
        {
            var dzRadius = radius * Math.Clamp(DeadzonePercent, 0.0, 30.0) / 100.0;
            if (dzRadius > 0.5)
            {
                dc.DrawEllipse(DeadzoneFill, DeadzonePen, center, dzRadius, dzRadius);
            }
        }
        else
        {
            var dzX = radius * Math.Clamp(DeadzoneXPercent, 0.0, 30.0) / 100.0;
            var dzY = radius * Math.Clamp(DeadzoneYPercent, 0.0, 30.0) / 100.0;
            if (dzX > 0.5 || dzY > 0.5)
            {
                dc.DrawRectangle(DeadzoneFill, DeadzonePen, new Rect(center.X - dzX, center.Y - dzY, dzX * 2.0, dzY * 2.0));
            }
        }

        if (ShowSecondaryDot)
        {
            var sx = DeadzoneProcessor.NormalizeAxis(SecondaryXValue);
            var sy = DeadzoneProcessor.NormalizeAxis(SecondaryYValue);
            var sPoint = new Point(center.X + (sx * radius), center.Y - (sy * radius));
            dc.DrawEllipse(SecondaryDotBrush, null, sPoint, 4.0, 4.0);
        }

        var nx = DeadzoneProcessor.NormalizeAxis(XValue);
        var ny = DeadzoneProcessor.NormalizeAxis(YValue);
        var pPoint = new Point(center.X + (nx * radius), center.Y - (ny * radius));

        var vectorPen = new Pen(DotBrush, 1.5);
        dc.DrawLine(vectorPen, center, pPoint);
        dc.DrawEllipse(DotBrush, null, pPoint, 5.5, 5.5);

        if (!string.IsNullOrEmpty(Label))
        {
            var text = new FormattedText(
                Label,
                CultureInfo.CurrentUICulture,
                FlowDirection.LeftToRight,
                new Typeface("Segoe UI"),
                10,
                LabelBrush,
                VisualTreeHelper.GetDpi(this).PixelsPerDip);
            dc.DrawText(text, new Point(center.X - (text.Width / 2.0), center.Y + radius - text.Height - 3));
        }
    }
}
