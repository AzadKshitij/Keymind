; Keymind per-user installer and in-place upgrader.
;
; Built by tools/installer/build-installer.ps1, which passes:
;   VERSION, VERSION4, EXE_PATH, OUTFILE, ICON_PATH, ROOT, INSTALL_SIZE_KB
;
; It installs for the current user only (no administrator rights), into
; %LOCALAPPDATA%\Programs\Keymind. Running a newer installer over an older
; version stops the old tray/window first, replaces the files, keeps all user
; data in %LOCALAPPDATA%\Keymind, and moves an existing "Start at login" entry
; to the new executable.

Unicode true

!include "MUI2.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!ifndef VERSION4
  !define VERSION4 "0.0.0.0"
!endif
!ifndef EXE_PATH
  !error "EXE_PATH is required"
!endif
!ifndef OUTFILE
  !define OUTFILE "Keymind-Setup-${VERSION}.exe"
!endif
!ifndef ICON_PATH
  !define ICON_PATH "assets\icon.ico"
!endif
!ifndef ROOT
  !define ROOT "."
!endif
!ifndef INSTALL_SIZE_KB
  !define INSTALL_SIZE_KB 12000
!endif

!define APP_NAME "Keymind"
!define APP_EXE "keymind.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Keymind"
!define AUTOSTART_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define AUTOSTART_VALUE "Keymind"

Name "${APP_NAME} ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\Keymind"
InstallDirRegKey HKCU "${UNINST_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma

VIProductVersion "${VERSION4}"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${APP_NAME} Setup"
VIAddVersionKey "CompanyName" "Azad Kshitij"
VIAddVersionKey "LegalCopyright" "Copyright 2026 Azad Kshitij"

!define MUI_ICON "${ICON_PATH}"
!define MUI_UNICON "${ICON_PATH}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Start ${APP_NAME}"
!define MUI_FINISHPAGE_LINK "Keymind on GitHub"
!define MUI_FINISHPAGE_LINK_LOCATION "https://github.com/AzadKshitij/Keymind"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

; Stop a running Keymind, wherever it was started from (an older zip or an
; installed copy), so its executable can be replaced. It first asks the old
; tray to quit cleanly, then force-stops anything still left.
!macro STOP_RUNNING_KEYMIND
  nsExec::ExecToLog 'powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -Command "Get-Process keymind -ErrorAction SilentlyContinue | ForEach-Object { try { Start-Process -FilePath $$_.Path -ArgumentList --quit -WindowStyle Hidden } catch {} }; Start-Sleep -Milliseconds 1000; Get-Process keymind -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue"'
  Sleep 150
!macroend

Section "Keymind" SEC_MAIN
  SetShellVarContext current

  !insertmacro STOP_RUNNING_KEYMIND

  SetOutPath "$INSTDIR"
  File "/oname=${APP_EXE}" "${EXE_PATH}"
  File "/oname=LICENSE" "${ROOT}\LICENSE"
  File "/oname=NOTICE" "${ROOT}\NOTICE"
  File "/oname=THIRD_PARTY_LICENSES.md" "${ROOT}\THIRD_PARTY_LICENSES.md"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; Start menu shortcut (re-created on every update)
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk" "$INSTDIR\uninstall.exe"

  ; Keep "Start at login" if the user had switched it on, now pointing at the installed copy
  ReadRegStr $0 HKCU "${AUTOSTART_KEY}" "${AUTOSTART_VALUE}"
  StrCmp $0 "" no_autostart
    WriteRegStr HKCU "${AUTOSTART_KEY}" "${AUTOSTART_VALUE}" "$\"$INSTDIR\${APP_EXE}$\" --background"
  no_autostart:

  ; Add/Remove Programs entry (per user, no administrator rights)
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "Azad Kshitij"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" "$\"$INSTDIR\uninstall.exe$\" /S"
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" ${INSTALL_SIZE_KB}
SectionEnd

Section "Uninstall"
  SetShellVarContext current

  !insertmacro STOP_RUNNING_KEYMIND

  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\NOTICE"
  Delete "$INSTDIR\THIRD_PARTY_LICENSES.md"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"
  Delete "$DESKTOP\${APP_NAME}.lnk"

  ; Only remove a start-at-login entry that points at this installation
  ReadRegStr $0 HKCU "${AUTOSTART_KEY}" "${AUTOSTART_VALUE}"
  StrCmp $0 "$\"$INSTDIR\${APP_EXE}$\" --background" 0 keep_autostart
    DeleteRegValue HKCU "${AUTOSTART_KEY}" "${AUTOSTART_VALUE}"
  keep_autostart:

  DeleteRegKey HKCU "${UNINST_KEY}"
  ; User data in %LOCALAPPDATA%\Keymind (settings, learned words) is deliberately kept.
SectionEnd
