fn main() {
    println!("cargo:rerun-if-env-changed=DRIFTBRIDGE_NO_ADMIN_MANIFEST");
    println!("cargo:rerun-if-changed=../src/WindowsControllerBridge.App/Assets/NepiDriftBridge.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let mut res = winresource::WindowsResource::new();
        let ico_path = "../src/WindowsControllerBridge.App/Assets/NepiDriftBridge.ico";
        if std::path::Path::new(ico_path).exists() {
            res.set_icon(ico_path);
        }

        res.set("ProductName", "Nepi DriftBridge");
        res.set("FileDescription", "Controller Deadzone Correction & Virtual Gamepad Bridge");
        res.set("CompanyName", "Nepi");
        res.set("LegalCopyright", "Copyright (c) 2026 Nepi");
        res.set("ProductVersion", "1.3.0");
        res.set("FileVersion", "1.3.0");

        let no_admin = std::env::var("DRIFTBRIDGE_NO_ADMIN_MANIFEST")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);

        if !no_admin {
            res.set_manifest(
                r#"<?xml version="1.0" encoding="utf-8"?>
<assembly manifestVersion="1.0" xmlns="urn:schemas-microsoft-com:asm.v1">
  <assemblyIdentity version="1.0.0.0" name="NepiDriftBridge.app"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v2">
    <security>
      <requestedPrivileges xmlns="urn:schemas-microsoft-com:asm.v3">
        <requestedExecutionLevel level="requireAdministrator" uiAccess="false" />
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}" />
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>"#,
            );
        }

        if let Err(e) = res.compile() {
            println!("cargo:warning=winresource failed: {e}");
        }
    }
}
