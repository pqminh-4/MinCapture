; MinCapture Sequoia Studio — Automatic DirectShow x64 Virtual Camera COM Hooks
; Disables WoW64 filesystem redirection on 64-bit Windows so System32\regsvr32.exe
; registers and unregisters mincapture-vcam64.dll reliably without blocking silent OTA updates.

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
    IfFileExists "$INSTDIR\resources\mincapture-vcam64.dll" 0 _vcam_uninst_skip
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
    _vcam_uninst_skip:
!macroend
