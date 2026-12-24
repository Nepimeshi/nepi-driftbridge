using System.ComponentModel;
using System.Windows;
using WindowsControllerBridge.App.ViewModels;

namespace WindowsControllerBridge.App;

public partial class MainWindow : Window
{
    private readonly MainViewModel _viewModel;

    public MainWindow()
    {
        InitializeComponent();
        _viewModel = new MainViewModel();
        DataContext = _viewModel;
        Closing += OnWindowClosing;
    }

    private void OnWindowClosing(object? sender, CancelEventArgs e)
    {
        _viewModel.ShutdownSafe();
        _viewModel.Dispose();
    }
}
