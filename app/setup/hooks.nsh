; The speech model can be downloaded again, so it does not stay behind.
; An installer that replaces an older version runs the uninstaller in its own
; folder instead of a temporary one; the model is then still needed.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
  ${AndIf} $EXEDIR != $INSTDIR
    SetShellVarContext current
    RMDir /r "$LOCALAPPDATA\${BUNDLEID}\model"
    RMDir "$LOCALAPPDATA\${BUNDLEID}"
  ${EndIf}
!macroend
