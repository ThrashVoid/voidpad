; VoidPad installer (per-user, no admin rights needed)
Target amd64-unicode
SetCompressor /SOLID lzma

!define APPNAME "VoidPad"
!ifndef VERSION
  !define VERSION "1.0.0"
!endif
!define EXE "VoidPad.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\VoidPad"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${APPNAME}"
OutFile "..\dist\VoidPad-Setup-${VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\VoidPad"
InstallDirRegKey HKCU "Software\VoidPad" "InstallDir"
RequestExecutionLevel user
BrandingText "VoidPad ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "VoidPad"
VIAddVersionKey "FileDescription" "VoidPad Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Copyright (c) 2026 Shaik Hanif"
VIAddVersionKey "CompanyName" "VoidPad"

!include "MUI2.nsh"
!include "FileFunc.nsh"

!define MUI_ICON "..\res\voidpad.ico"
!define MUI_UNICON "..\res\voidpad.ico"
!define MUI_ABORTWARNING
!define MUI_WELCOMEFINISHPAGE_BITMAP "..\res\installer-side.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "..\res\installer-side.bmp"

!define MUI_WELCOMEPAGE_TITLE "Welcome to VoidPad"
!define MUI_WELCOMEPAGE_TEXT "VoidPad turns your touchpad into music controls.$\r$\n$\r$\nHold Caps Lock (or another key you choose) and:$\r$\n  - swipe left or right for previous / next track$\r$\n  - tap or click to play / pause$\r$\n  - swipe up or down to change the volume$\r$\n$\r$\nIt installs just for you and doesn't need admin rights."
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Open VoidPad now"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

; Ask a running VoidPad to quit, then wait (up to ~6 s) until its exe can be removed.
!macro CLOSE_RUNNING
  IfFileExists "$INSTDIR\${EXE}" 0 cr_done
    ExecWait '"$INSTDIR\${EXE}" --quit'
    StrCpy $R9 0
  cr_retry:
    Delete "$INSTDIR\${EXE}"
    IfFileExists "$INSTDIR\${EXE}" 0 cr_done
    IntOp $R9 $R9 + 1
    IntCmp $R9 24 cr_done
    Sleep 250
    Goto cr_retry
  cr_done:
!macroend

Function CloseRunning
  !insertmacro CLOSE_RUNNING
FunctionEnd

Function un.CloseRunning
  !insertmacro CLOSE_RUNNING
FunctionEnd

Section "VoidPad (required)" SecMain
  SectionIn RO
  Call CloseRunning
  SetOutPath "$INSTDIR"
  File "..\dist\stage\${EXE}"
  File "..\dist\stage\README.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateShortcut "$SMPROGRAMS\VoidPad.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}" 0

  WriteRegStr HKCU "Software\VoidPad" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "VoidPad"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "VoidPad"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" "$0"
SectionEnd

Section "Start with Windows" SecStartup
  WriteRegStr HKCU "${RUN_KEY}" "VoidPad" '"$INSTDIR\${EXE}" --tray'
SectionEnd

Section "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\VoidPad.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}" 0
SectionEnd
Function .onInit
  ; Desktop shortcut is optional and off by default
  SectionSetFlags ${SecDesktop} 0
FunctionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} "The VoidPad app and a Start menu shortcut."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecStartup} "Run VoidPad quietly in the tray when you sign in. You can change this later in VoidPad's settings."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Put a VoidPad shortcut on the desktop."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  Call un.CloseRunning
  DeleteRegValue HKCU "${RUN_KEY}" "VoidPad"
  Delete "$SMPROGRAMS\VoidPad.lnk"
  Delete "$DESKTOP\VoidPad.lnk"
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\README.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$APPDATA\VoidPad\settings.ini"
  RMDir "$APPDATA\VoidPad"
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\VoidPad"
SectionEnd
