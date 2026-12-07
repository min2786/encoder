; 예전 버전(1.0.1, Electron)이 있으면 먼저 지웁니다.
!macro NSIS_HOOK_PREINSTALL
  IfFileExists "$LOCALAPPDATA\Programs\sid-encoder\Uninstall SID Encoder.exe" 0 sid_no_old
    ExecWait '"$LOCALAPPDATA\Programs\sid-encoder\Uninstall SID Encoder.exe" /S _?=$LOCALAPPDATA\Programs\sid-encoder'
    Delete "$LOCALAPPDATA\Programs\sid-encoder\Uninstall SID Encoder.exe"
    RMDir "$LOCALAPPDATA\Programs\sid-encoder"
  sid_no_old:
!macroend
