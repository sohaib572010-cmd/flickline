; Runs before the files of the new version are copied.
;
; Windows cannot replace a running program, and the installer would stop with a question. After
; an update from inside the app an ffmpeg.exe may still be closing: wait for it (10 s at most).
; Then remove the old FFmpeg, whose DLL names change between versions, so nothing old stays.
; Only this folder: the caches of the user are next to it in $INSTDIR.
!macro NSIS_HOOK_PREINSTALL
  Push $0
  Push $1
  StrCpy $1 0
  flickline_wait:
    IfFileExists "$INSTDIR\ffmpeg\ffmpeg.exe" 0 flickline_ready
    ClearErrors
    FileOpen $0 "$INSTDIR\ffmpeg\ffmpeg.exe" a
    IfErrors flickline_busy
    FileClose $0
    RMDir /r "$INSTDIR\ffmpeg"
    Goto flickline_ready
  flickline_busy:
    IntOp $1 $1 + 1
    IntCmp $1 40 flickline_ready
    Sleep 250
    Goto flickline_wait
  flickline_ready:
  ClearErrors
  Pop $1
  Pop $0
!macroend
