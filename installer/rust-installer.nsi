Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!ifndef VERSION
  !define VERSION "0.4.1"
!endif
!ifndef EXE_SOURCE
  !define EXE_SOURCE "..\src-tauri\target\release\poe2-price-checker.exe"
!endif
!ifndef ICON_SOURCE
  !define ICON_SOURCE "..\assets\icon.ico"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\PoE-2-Price-Checker-Setup-${VERSION}.exe"
!endif

!define APP_NAME "PoE 2 Price Checker"
!define APP_EXE "PoE 2 Price Checker.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\PoE2PriceChecker"
!define OLD_ELECTRON_SOFTWARE "Software\bd65cf77-f854-55c1-84b8-d8f80b67e745"
!define OLD_ELECTRON_UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\bd65cf77-f854-55c1-84b8-d8f80b67e745"

Name "${APP_NAME} ${VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\poe2-price-checker"
Icon "${ICON_SOURCE}"
UninstallIcon "${ICON_SOURCE}"

!include "MUI2.nsh"
!define MUI_ICON "${ICON_SOURCE}"
!define MUI_UNICON "${ICON_SOURCE}"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${APP_NAME}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Russian"

Function .onInit
  ; Reuse existing install folder from our Rust installer or previous Electron 0.3.x installer
  ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "InstallLocation"
  ${If} $0 != ""
    StrCpy $INSTDIR $0
  ${Else}
    ReadRegStr $0 HKCU "${OLD_ELECTRON_SOFTWARE}" "InstallLocation"
    ${If} $0 != ""
      StrCpy $INSTDIR $0
    ${Else}
      ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\local.poe2.pricechecker" "InstallLocation"
      ${If} $0 != ""
        StrCpy $INSTDIR $0
      ${EndIf}
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "Install"
  ; Close running instances (both Electron and Rust exe names)
  nsExec::ExecToStack 'taskkill /F /IM "${APP_EXE}"'
  Pop $0
  Pop $1
  nsExec::ExecToStack 'taskkill /F /IM "poe2-price-checker.exe"'
  Pop $0
  Pop $1
  Sleep 500

  SetOutPath "$INSTDIR"

  ; Remove legacy Electron runtime files while leaving %APPDATA%\PoE 2 Price Checker intact
  RMDir /r "$INSTDIR\resources"
  RMDir /r "$INSTDIR\locales"
  Delete "$INSTDIR\*.dll"
  Delete "$INSTDIR\*.pak"
  Delete "$INSTDIR\*.dat"
  Delete "$INSTDIR\*.bin"
  Delete "$INSTDIR\*.json"
  Delete "$INSTDIR\LICENSES.chromium.html"
  Delete "$INSTDIR\LICENSE.electron.txt"
  Delete "$INSTDIR\chrome_*.pak"
  Delete "$INSTDIR\Uninstall ${APP_NAME}.exe"

  ; Install standalone native Rust + Tauri 2 binary under the same exe name (keeps taskbar pins working)
  File "/oname=${APP_EXE}" "${EXE_SOURCE}"

  ; Shortcuts
  CreateShortCut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0

  ; Uninstaller & Add/Remove Programs metadata
  WriteUninstaller "$INSTDIR\Uninstall ${APP_NAME}.exe"
  DeleteRegKey HKCU "${OLD_ELECTRON_UNINSTALL}"
  DeleteRegKey HKCU "${OLD_ELECTRON_SOFTWARE}"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\local.poe2.pricechecker"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "PoE 2 Price Checker"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall ${APP_NAME}.exe"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" 5600
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1

  ; Auto-launch after silent auto-update (--updated / --force-run)
  IfSilent 0 +2
    Exec '"$INSTDIR\${APP_EXE}"'
SectionEnd

Section "Uninstall"
  nsExec::ExecToStack 'taskkill /F /IM "${APP_EXE}"'
  Pop $0
  Pop $1
  Sleep 300

  Delete "$SMPROGRAMS\${APP_NAME}.lnk"
  Delete "$DESKTOP\${APP_NAME}.lnk"
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\Uninstall ${APP_NAME}.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
