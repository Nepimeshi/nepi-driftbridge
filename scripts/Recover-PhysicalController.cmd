@echo off
setlocal
echo Nepi DriftBridge - Emergency HidHide Recovery
echo Controller Deadzone Correction ^& Virtual Gamepad Bridge
echo.

net session >nul 2>&1
if %errorlevel% neq 0 (
    echo Requesting Administrator privileges...
    powershell -NoProfile -Command "Start-Process -FilePath '%~f0' -Verb RunAs"
    exit /b
)

set "HH1=C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe"
set "HH2=C:\Program Files\Nefarius Software Solutions\HidHide\HidHideCLI.exe"
set "HH3=C:\Program Files (x86)\Nefarius Software Solutions\HidHide\HidHideCLI.exe"

if exist "%HH1%" (
    "%HH1%" --cloak-off
    goto done
)
if exist "%HH2%" (
    "%HH2%" --cloak-off
    goto done
)
if exist "%HH3%" (
    "%HH3%" --cloak-off
    goto done
)

echo ERROR: HidHideCLI.exe was not found in standard installation paths.
pause
exit /b 1

:done
echo.
echo Done! HidHide cloaking has been disabled (--cloak-off).
echo Your physical controller should now be visible to Windows and all apps.
pause
