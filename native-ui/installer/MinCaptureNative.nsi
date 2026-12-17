; MinCapture Pure Rust Native Iced 0.14 (MinDesign v2 Laser Cyan-Indigo — Zero WebView2, Zero .NET) Per-Machine NSIS Installer
Unicode True
!include "MUI2.nsh"
!include "x64.nsh"
!include "FileFunc.nsh"
!include "..\..\src-tauri\nsis\vcam-hooks.nsh"

!define APP_NAME "MinCapture"
!ifndef APP_VERSION
  !define APP_VERSION "0.3.0"
!endif
!define APP_PUBLISHER "MinCapture Studio"
!define APP_EXE "MinCapture.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "..\..\dist-native\MinCapture_Native_${APP_VERSION}_x64-setup.exe"
InstallDir "$PROGRAMFILES64\${APP_NAME}"
InstallDirRegKey HKLM "${UNINST_KEY}" "InstallLocation"
; Per-machine admin elevation guarantees HKLM DirectShow COM registration succeeds cleanly.
RequestExecutionLevel admin
SetCompressor /SOLID lzma

!define MUI_ABORTWARNING
!define MUI_ICON "..\..\src-tauri\icons\icon.ico"
!define MUI_UNICON "..\..\src-tauri\icons\icon.ico"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_BITMAP "..\..\src-tauri\icons\nsis-header.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP "..\..\src-tauri\icons\nsis-sidebar.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "..\..\src-tauri\icons\nsis-sidebar.bmp"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "Vietnamese"
!insertmacro MUI_LANGUAGE "English"

Function .onInit
    ${IfNot} ${RunningX64}
        MessageBox MB_OK|MB_ICONSTOP "MinCapture requires 64-bit Windows 10/11 (x64)."
        Abort
    ${EndIf}
    SetRegView 64
    SetShellVarContext all
FunctionEnd

Function un.onInit
    SetRegView 64
    SetShellVarContext all
FunctionEnd

Section "MinCapture Pure Rust Native (Iced 0.14)" SecMain
    SectionIn RO

    ; Gracefully stop any running MinCapture instance before replacing binaries
    DetailPrint "Stopping running MinCapture processes (if any)..."
    nsExec::ExecToLog 'taskkill /IM "${APP_EXE}" /T /F'
    Sleep 400

    ; Unregister older VCam DLL cleanly before overwriting
    IfFileExists "$INSTDIR\resources\mincapture-vcam64.dll" 0 _pre_upgrade_skip
        !insertmacro NSIS_HOOK_PREUNINSTALL
    _pre_upgrade_skip:

    ; Clean up legacy Avalonia/.NET & FFI artifacts on upgrade to Pure Rust Iced
    Delete "$INSTDIR\mincapture_ffi.dll"
    Delete "$INSTDIR\MinCapture.App.*"
    Delete "$INSTDIR\Avalonia*.dll"
    Delete "$INSTDIR\SkiaSharp*.dll"
    Delete "$INSTDIR\libSkiaSharp.dll"
    Delete "$INSTDIR\libHarfBuzzSharp.dll"
    Delete "$INSTDIR\coreclr.dll"
    Delete "$INSTDIR\clrjit.dll"
    Delete "$INSTDIR\hostfxr.dll"
    Delete "$INSTDIR\hostpolicy.dll"
    Delete "$INSTDIR\System.*.dll"
    Delete "$INSTDIR\Microsoft.*.dll"

    SetOutPath "$INSTDIR"
    File /r "..\..\dist-native\publish\*.*"

    CreateDirectory "$SMPROGRAMS\${APP_NAME}"
    CreateShortcut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
    CreateShortcut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0

    WriteUninstaller "$INSTDIR\Uninstall.exe"

    ; Calculate exact installed size (KB) for Windows Apps & Features
    ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
    IntFmt $0 "0x%08X" $0

    WriteRegStr HKLM "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
    WriteRegStr HKLM "${UNINST_KEY}" "DisplayVersion" "${APP_VERSION}"
    WriteRegStr HKLM "${UNINST_KEY}" "Publisher" "${APP_PUBLISHER}"
    WriteRegStr HKLM "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE},0"
    WriteRegStr HKLM "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKLM "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegStr HKLM "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
    WriteRegDWORD HKLM "${UNINST_KEY}" "EstimatedSize" "$0"
    WriteRegDWORD HKLM "${UNINST_KEY}" "NoModify" 1
    WriteRegDWORD HKLM "${UNINST_KEY}" "NoRepair" 1

    !insertmacro NSIS_HOOK_POSTINSTALL

    ; When invoked silently by the built-in Ed25519 Auto-Updater, relaunch MinCapture
    IfSilent 0 _skip_silent_launch
        Exec '"$INSTDIR\${APP_EXE}"'
    _skip_silent_launch:
SectionEnd

Section "Uninstall"
    DetailPrint "Stopping running MinCapture processes (if any)..."
    nsExec::ExecToLog 'taskkill /IM "${APP_EXE}" /T /F'
    Sleep 400

    !insertmacro NSIS_HOOK_PREUNINSTALL

    ; Also unregister any per-user copied VCam DLL registered previously via in-app UAC
    IfFileExists "$LOCALAPPDATA\MinCapture\MinCapture\vcam\mincapture-vcam64.dll" 0 _uninst_local_vcam_skip
        ${If} ${RunningX64}
            ${DisableX64FSRedirection}
            nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /u /s "$LOCALAPPDATA\MinCapture\MinCapture\vcam\mincapture-vcam64.dll"'
            ${EnableX64FSRedirection}
        ${EndIf}
    _uninst_local_vcam_skip:

    Delete "$DESKTOP\${APP_NAME}.lnk"
    RMDir /r "$SMPROGRAMS\${APP_NAME}"

    ; Safe uninstall: only delete MinCapture application artifacts (never `RMDir /r "$INSTDIR"` on arbitrary user paths)
    Delete /REBOOTOK "$INSTDIR\${APP_EXE}"
    Delete /REBOOTOK "$INSTDIR\Uninstall.exe"
    Delete /REBOOTOK "$INSTDIR\*.dll"
    Delete /REBOOTOK "$INSTDIR\*.json"
    Delete /REBOOTOK "$INSTDIR\*.dat"
    Delete /REBOOTOK "$INSTDIR\*.pdb"
    Delete /REBOOTOK "$INSTDIR\resources\mincapture-vcam64.dll"
    RMDir "$INSTDIR\resources"
    RMDir "$INSTDIR"

    DeleteRegKey HKLM "${UNINST_KEY}"
    DeleteRegKey HKCU "${UNINST_KEY}"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP_NAME}"
SectionEnd
