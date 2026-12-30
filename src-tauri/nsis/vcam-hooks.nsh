; MinCapture Studio Crimson — Automatic DirectShow x64 Virtual Camera COM Hooks
; Disables WoW64 filesystem redirection on 64-bit Windows so System32\regsvr32.exe
; registers and unregisters mincapture-vcam64.dll cleanly without leaving registry or staged DLL residue.

!include "x64.nsh"

!macro NSIS_HOOK_POSTINSTALL
    IfFileExists "$INSTDIR\resources\mincapture-vcam64.dll" 0 _vcam_post_skip
        DetailPrint "Registering MinCapture Virtual Camera (DirectShow x64)..."
        ${If} ${RunningX64}
            ${DisableX64FSRedirection}
            nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /s "$INSTDIR\resources\mincapture-vcam64.dll"'
            Pop $0
            ${EnableX64FSRedirection}
        ${Else}
            nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /s "$INSTDIR\resources\mincapture-vcam64.dll"'
            Pop $0
        ${EndIf}
        ${If} $0 == 0
            DetailPrint "MinCapture Virtual Camera registered successfully."
        ${Else}
            DetailPrint "Virtual Camera registration returned code $0 (can be re-registered inside Settings)."
        ${EndIf}
    _vcam_post_skip:
!macroend

!macro NSIS_HOOK_PREUNINSTALL
    ; 1. Clean Windows Autostart registry entry for current user
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "MinCapture"

    ; 2. Unregister bundled Virtual Camera DLL in $INSTDIR
    IfFileExists "$INSTDIR\resources\mincapture-vcam64.dll" 0 _vcam_uninst_staged
        DetailPrint "Unregistering MinCapture Virtual Camera (DirectShow x64)..."
        ${If} ${RunningX64}
            ${DisableX64FSRedirection}
            nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /u /s "$INSTDIR\resources\mincapture-vcam64.dll"'
            Pop $0
            ${EnableX64FSRedirection}
        ${Else}
            nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /u /s "$INSTDIR\resources\mincapture-vcam64.dll"'
            Pop $0
        ${EndIf}

    ; 3. Also unregister and remove any user-staged Virtual Camera DLL in %LOCALAPPDATA%
    _vcam_uninst_staged:
    ReadRegStr $1 HKLM "SOFTWARE\Classes\CLSID\{B8E4C712-9F3A-4D2E-A61B-5C8D9E2F4A10}\InprocServer32" ""
    StrCmp $1 "" _vcam_check_hkcu
    IfFileExists "$1" 0 _vcam_check_hkcu
        ${If} ${RunningX64}
            ${DisableX64FSRedirection}
            nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /u /s "$1"'
            Pop $0
            ${EnableX64FSRedirection}
        ${Else}
            nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /u /s "$1"'
            Pop $0
        ${EndIf}

    _vcam_check_hkcu:
    ReadRegStr $1 HKCU "SOFTWARE\Classes\CLSID\{B8E4C712-9F3A-4D2E-A61B-5C8D9E2F4A10}\InprocServer32" ""
    StrCmp $1 "" _vcam_clean_localappdata
    IfFileExists "$1" 0 _vcam_clean_localappdata
        ${If} ${RunningX64}
            ${DisableX64FSRedirection}
            nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /u /s "$1"'
            Pop $0
            ${EnableX64FSRedirection}
        ${Else}
            nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /u /s "$1"'
            Pop $0
        ${EndIf}

    _vcam_clean_localappdata:
    IfFileExists "$LOCALAPPDATA\MinCapture\MinCapture\data\vcam\mincapture-vcam64.dll" 0 _vcam_uninst_done
        Delete "$LOCALAPPDATA\MinCapture\MinCapture\data\vcam\mincapture-vcam64.dll"
        RMDir "$LOCALAPPDATA\MinCapture\MinCapture\data\vcam"
    _vcam_uninst_done:
!macroend
