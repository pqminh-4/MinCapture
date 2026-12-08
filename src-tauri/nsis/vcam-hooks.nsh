; MinCapture Virtual Camera — Automatic DirectShow x64 COM Registration Hooks
; Automatically disables WoW64 filesystem redirection on 64-bit Windows so the
; 64-bit System32\regsvr32.exe registers/unregisters mincapture-vcam64.dll reliably.

!include "x64.nsh"

!macro NSIS_HOOK_POSTINSTALL
    IfFileExists "$INSTDIR\resources\mincapture-vcam64.dll" 0 _vcam_post_skip
        DetailPrint "Registering MinCapture Virtual Camera DirectShow x64 Filter..."
        ${If} ${RunningX64}
            ${DisableX64FSRedirection}
            nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /s "$INSTDIR\resources\mincapture-vcam64.dll"'
            ${EnableX64FSRedirection}
        ${Else}
            nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /s "$INSTDIR\resources\mincapture-vcam64.dll"'
        ${EndIf}
    _vcam_post_skip:
!macroend

!macro NSIS_HOOK_PREUNINSTALL
    IfFileExists "$INSTDIR\resources\mincapture-vcam64.dll" 0 _vcam_uninst_skip
        DetailPrint "Unregistering MinCapture Virtual Camera DirectShow x64 Filter..."
        ${If} ${RunningX64}
            ${DisableX64FSRedirection}
            nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /u /s "$INSTDIR\resources\mincapture-vcam64.dll"'
            ${EnableX64FSRedirection}
        ${Else}
            nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /u /s "$INSTDIR\resources\mincapture-vcam64.dll"'
        ${EndIf}
    _vcam_uninst_skip:
!macroend
