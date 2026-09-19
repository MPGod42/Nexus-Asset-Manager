!macro NSIS_HOOK_PREINSTALL
  nsExec::ExecToLog 'taskkill /F /IM "${MAINBINARYNAME}.exe" /T'
  ; The app owns llama-server, but terminating the app during an upgrade does
  ; not reliably terminate its child process. It keeps ggml-*.dll files in the
  ; bundled runtime loaded, which prevents NSIS from replacing them.
  nsExec::ExecToLog 'taskkill /F /IM llama-server.exe /T'
  nsExec::Exec 'cmd /c taskkill /F /IM prevhost.exe /T >NUL 2>&1'
  Sleep 400
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Always re-register the DLL that was just copied. Skipping this when the
  ; CLSID was already listed left Explorer on a previous build's handler.
  StrCpy $1 "$INSTDIR\Nexus3DPreviewHandler.dll"
  ${If} ${FileExists} "$1"
    nsExec::Exec 'cmd /c taskkill /F /IM prevhost.exe /T >NUL 2>&1'
    Sleep 400
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --register-preview-handler' $2
    DetailPrint "preview handler register exit code: $2"
    nsExec::Exec 'cmd /c taskkill /F /IM prevhost.exe /T >NUL 2>&1'
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::ExecToLog 'taskkill /F /IM "${MAINBINARYNAME}.exe" /T'
  nsExec::ExecToLog 'taskkill /F /IM llama-server.exe /T'
  nsExec::Exec 'cmd /c taskkill /F /IM prevhost.exe /T >NUL 2>&1'
  Sleep 400

  ${If} ${FileExists} "$INSTDIR\Nexus3DPreviewHandler.dll"
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --unregister-preview-handler' $2
    DetailPrint "preview handler unregister exit code: $2"
  ${EndIf}
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Tauri's default wipe only removes %APPDATA%/<bundle id>. App data lives in
  ; %APPDATA%\asset-manager; Explorer preview settings are under LocalAppData.
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    RMDir /r "$APPDATA\asset-manager"
    RMDir /r "$LOCALAPPDATA\NexusAssetManager"
    RMDir /r "$APPDATA\${BUNDLEID}"
    RMDir /r "$LOCALAPPDATA\${BUNDLEID}"
    DeleteRegKey HKCU "Software\NexusAssetManager"
    DeleteRegKey HKLM "Software\NexusAssetManager"
  ${EndIf}
!macroend
