; FlatterScan installer for Windows (built by make-windows.sh with NSIS).
; Installs for everyone on the computer (Program Files, shortcuts for all
; users) or just for the current user, as chosen on the second page.
; Each person's settings and unsaved scans live in their own %APPDATA%\FlatterScan and are never
; touched by the installer or uninstaller.

Unicode true
!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!define APP "FlatterScan"
!define REG_KEY "Software\FlatterScan"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\FlatterScan"

Name "${APP}"
OutFile "..\..\target\windows\FlatterScan Setup ${VERSION}.exe"
SetCompressor /SOLID lzma
Icon "icon.ico"
UninstallIcon "icon.ico"
BrandingText "${APP} ${VERSION}"

; Everyone or just me. "Highest" asks an administrator to approve, which
; installing for everyone needs; others can still install just for themselves.
!define MULTIUSER_EXECUTIONLEVEL Highest
!define MULTIUSER_MUI
!define MULTIUSER_INSTALLMODE_COMMANDLINE
!define MULTIUSER_USE_PROGRAMFILES64
!define MULTIUSER_INSTALLMODE_INSTDIR "${APP}"
!define MULTIUSER_INSTALLMODE_DEFAULT_REGISTRY_KEY "${REG_KEY}"
!define MULTIUSER_INSTALLMODE_DEFAULT_REGISTRY_VALUENAME "InstallMode"
!define MULTIUSER_INSTALLMODE_INSTDIR_REGISTRY_KEY "${REG_KEY}"
!define MULTIUSER_INSTALLMODE_INSTDIR_REGISTRY_VALUENAME "InstallDir"
!include "MultiUser.nsh"
!include "MUI2.nsh"
!include "LogicLib.nsh"

!define MUI_ICON "icon.ico"
!define MUI_UNICON "icon.ico"
; Started through File Explorer, so it doesn't run as administrator: Windows
; blocks dropping files on a program that does.
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION OpenApp
!define MUI_FINISHPAGE_RUN_TEXT "Open FlatterScan now"
!insertmacro MUI_PAGE_WELCOME
!define MULTIUSER_INSTALLMODEPAGE_TEXT_TOP "Who should be able to use FlatterScan on this computer? Everyone keeps their own scans and settings."
!define MULTIUSER_INSTALLMODEPAGE_TEXT_ALLUSERS "Anyone who uses this computer"
!define MULTIUSER_INSTALLMODEPAGE_TEXT_CURRENTUSER "Only for me"
!insertmacro MULTIUSER_PAGE_INSTALLMODE
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function OpenApp
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\FlatterScan.exe"'
FunctionEnd

Function .onInit
  SetRegView 64
  !insertmacro MULTIUSER_INIT
FunctionEnd

Function un.onInit
  SetRegView 64
  !insertmacro MULTIUSER_UNINIT
FunctionEnd

Section "Install"
  ; Close a running copy so it can be replaced (an update keeps everything).
  nsExec::Exec 'taskkill /IM "FlatterScan.exe" /F'
  Sleep 500
  SetOutPath "$INSTDIR"
  File "..\..\target\windows\FlatterScan.exe"
  WriteUninstaller "$INSTDIR\Uninstall FlatterScan.exe"

  ; Installed for everyone: let ordinary users change this one folder, so
  ; a new version can be put there without an administrator.
  ${If} $MultiUser.InstallMode == "AllUsers"
    nsExec::Exec 'icacls "$INSTDIR" /grant *S-1-5-32-545:(OI)(CI)M /T /Q'
  ${EndIf}

  ; $SMPROGRAMS and $DESKTOP are everyone's or just this user's, as chosen.
  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\FlatterScan.exe"
  CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\FlatterScan.exe"

  ; Remember where and how it was installed, for updates and uninstalling.
  WriteRegStr SHCTX "${REG_KEY}" "InstallDir" "$INSTDIR"
  WriteRegStr SHCTX "${REG_KEY}" "InstallMode" "$MultiUser.InstallMode"

  ; Listed in Settings > Apps, so it can be removed the usual way.
  WriteRegStr SHCTX "${UNINST_KEY}" "DisplayName" "${APP}"
  WriteRegStr SHCTX "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr SHCTX "${UNINST_KEY}" "Publisher" "${APP}"
  WriteRegStr SHCTX "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\FlatterScan.exe"
  WriteRegStr SHCTX "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr SHCTX "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall FlatterScan.exe" /$MultiUser.InstallMode'
  WriteRegDWORD SHCTX "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD SHCTX "${UNINST_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /IM "FlatterScan.exe" /F'
  Sleep 500
  Delete "$INSTDIR\FlatterScan.exe"
  Delete "$INSTDIR\Uninstall FlatterScan.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APP}.lnk"
  Delete "$DESKTOP\${APP}.lnk"
  DeleteRegKey SHCTX "${UNINST_KEY}"
  DeleteRegKey SHCTX "${REG_KEY}"
  ; Everyone's settings and unsaved scans in %APPDATA%\FlatterScan stay, in case of a reinstall.
SectionEnd
