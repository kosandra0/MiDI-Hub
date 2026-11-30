; Remove the per-user "start at sign-in" entry that the autostart setting may
; have created. Settings and profiles are deliberately left in place.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "MIDI Hub"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "MIDI Hub"
  ${EndIf}
!macroend
