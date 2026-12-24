using System.Text.Json;
using System.Text.Json.Serialization;
using WindowsControllerBridge.Core.Models;

namespace WindowsControllerBridge.Core.Settings;

public interface ISettingsStore
{
    string SettingsFilePath { get; }
    string LegacySettingsFilePath { get; }
    bool MigratedFromLegacy { get; }
    AppSettings Load();
    void Save(AppSettings settings);
}

public sealed class JsonSettingsStore : ISettingsStore
{
    private static readonly JsonSerializerOptions SerializerOptions = new()
    {
        WriteIndented = true,
        Converters = { new JsonStringEnumConverter() },
    };

    public string SettingsFilePath { get; }
    public string LegacySettingsFilePath { get; }
    public bool MigratedFromLegacy { get; private set; }

    public JsonSettingsStore(string? customPath = null, string? legacyPath = null)
    {
        var localAppData = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        SettingsFilePath = !string.IsNullOrWhiteSpace(customPath)
            ? customPath
            : Path.Combine(localAppData, "NepiDriftBridge", "settings.json");

        LegacySettingsFilePath = !string.IsNullOrWhiteSpace(legacyPath)
            ? legacyPath
            : Path.Combine(localAppData, "WindowsControllerBridge", "settings.json");
    }

    public AppSettings Load()
    {
        try
        {
            if (!File.Exists(SettingsFilePath) && File.Exists(LegacySettingsFilePath))
            {
                var targetDir = Path.GetDirectoryName(SettingsFilePath);
                if (!string.IsNullOrEmpty(targetDir))
                {
                    Directory.CreateDirectory(targetDir);
                }

                // Copy safely so the legacy configuration remains untouched as a backup.
                File.Copy(LegacySettingsFilePath, SettingsFilePath, overwrite: false);
                MigratedFromLegacy = true;
            }

            if (!File.Exists(SettingsFilePath))
            {
                return new AppSettings();
            }

            var json = File.ReadAllText(SettingsFilePath);
            var settings = JsonSerializer.Deserialize<AppSettings>(json, SerializerOptions);
            if (settings is null)
            {
                return new AppSettings();
            }

            settings.Deadzone ??= DeadzoneSettings.CreateDefault();
            settings.PollingRateHz = Math.Clamp(settings.PollingRateHz, 125, 500);
            settings.SelectedXInputSlot = Math.Clamp(settings.SelectedXInputSlot, 0, 3);
            return settings;
        }
        catch
        {
            return new AppSettings();
        }
    }

    public void Save(AppSettings settings)
    {
        ArgumentNullException.ThrowIfNull(settings);

        var dir = Path.GetDirectoryName(SettingsFilePath);
        if (!string.IsNullOrEmpty(dir))
        {
            Directory.CreateDirectory(dir);
        }

        var json = JsonSerializer.Serialize(settings, SerializerOptions);
        var tempPath = SettingsFilePath + ".tmp";
        File.WriteAllText(tempPath, json);
        File.Move(tempPath, SettingsFilePath, overwrite: true);
    }
}
