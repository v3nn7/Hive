; SPDX-License-Identifier: MPL-2.0
; Hive per-user Windows NSIS installer (mirrors port/tools/windows/code.iss).
;
; Build example:
;   makensis /V3 ^
;     /DSourceDir="native\target\Hive-win32-x64" ^
;     /DOutputDir="native\target" ^
;     /DArch=x64 ^
;     /DVersion=1.151.0.1 ^
;     /DRawVersion=1.151.0.1 ^
;     /DNameLong=Hive ^
;     /DNameShort=Hive ^
;     /DApplicationName=hive ^
;     /DRepoDir="." ^
;     port\tools\windows\hive.nsi

Unicode true
SetCompressor /SOLID lzma

!ifndef SourceDir
  !error "Missing /DSourceDir=<packaged Hive folder>"
!endif
!ifndef OutputDir
  !define OutputDir "native\target"
!endif
!ifndef Arch
  !define Arch "x64"
!endif
!ifndef Version
  !define Version "1.151.0.1"
!endif
!ifndef RawVersion
  !define RawVersion "1.151.0.1"
!endif
!ifndef NameLong
  !define NameLong "Hive"
!endif
!ifndef NameShort
  !define NameShort "Hive"
!endif
!ifndef ApplicationName
  !define ApplicationName "hive"
!endif
!ifndef RepoDir
  !define RepoDir "..\..\.."
!endif

!define REG_UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NameShort}"
!define REG_APP_PATHS "Software\Microsoft\Windows\CurrentVersion\App Paths\${ApplicationName}.exe"
!define URL_PROTOCOL  "${ApplicationName}"

Name "${NameLong} ${Version}"
OutFile "${OutputDir}\${NameShort}UserSetup-${Arch}-${Version}.exe"
InstallDir "$LOCALAPPDATA\Programs\${NameLong}"
InstallDirRegKey HKCU "${REG_UNINSTALL}" "InstallLocation"
RequestExecutionLevel user
BrandingText "${NameLong} ${Version}"

VIProductVersion "${RawVersion}"
VIAddVersionKey "ProductName" "${NameLong}"
VIAddVersionKey "CompanyName" "${NameLong}"
VIAddVersionKey "FileDescription" "${NameLong} Setup"
VIAddVersionKey "FileVersion" "${Version}"
VIAddVersionKey "ProductVersion" "${Version}"
VIAddVersionKey "LegalCopyright" "Copyright (C) Hive contributors. MPL-2.0."

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "WinMessages.nsh"
!include "x64.nsh"

!define MUI_ABORTWARNING
!define MUI_ICON "${RepoDir}\port\AppIcon.ico"
!define MUI_UNICON "${RepoDir}\port\AppIcon.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${RepoDir}\port\assets\nsis-wizard.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "${RepoDir}\port\assets\nsis-wizard.bmp"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "${RepoDir}\port\assets\nsis-header.bmp"
!define MUI_HEADERIMAGE_UNBITMAP "${RepoDir}\port\assets\nsis-header.bmp"
!define MUI_WELCOMEPAGE_TITLE "Welcome to ${NameLong} Setup"
!define MUI_WELCOMEPAGE_TEXT "This will install ${NameLong} ${Version} (${Arch}) for the current user.$\r$\n$\r$\nClick Next to continue."
!define MUI_FINISHPAGE_RUN "$INSTDIR\${ApplicationName}.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${NameLong}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${RepoDir}\LICENSE.txt"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

; ---------------------------------------------------------------------------
; Helper functions: user PATH update & environment broadcast
; ---------------------------------------------------------------------------

!macro BroadcastEnvChange
  SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=5000
!macroend

; Adds $0 to HKCU\Environment\Path if not already present (case-insensitive check).
Function AddToUserPath
  Exch $0 ; directory to add
  Push $1 ; current PATH
  Push $2 ; haystack ";PATH;"
  Push $3 ; needle ";dir;"
  Push $4 ; temp index/char

  ReadRegStr $1 HKCU "Environment" "Path"
  StrCpy $2 ";$1;"
  StrCpy $3 ";$0;"

  ; Simple case-insensitive substring check using PowerShell-free loop
  Push $1
  StrLen $4 $0
  ${If} $1 == ""
    WriteRegExpandStr HKCU "Environment" "Path" "$0"
  ${Else}
    ; Use nsExec-free exact check via helper substring search
    Push "$2"
    Push "$3"
    Call StrContainsCI
    Pop $4
    ${If} $4 == ""
      ; Check trailing semicolon
      StrCpy $4 $1 "" -1
      ${If} $4 == ";"
        WriteRegExpandStr HKCU "Environment" "Path" "$1$0"
      ${Else}
        WriteRegExpandStr HKCU "Environment" "Path" "$1;$0"
      ${EndIf}
    ${EndIf}
  ${EndIf}
  Pop $1

  !insertmacro BroadcastEnvChange

  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

; Removes $0 from HKCU\Environment\Path (case-insensitive exact entry match).
Function un.RemoveFromUserPath
  Exch $0 ; directory to remove
  Push $1 ; remaining PATH
  Push $2 ; new PATH
  Push $3 ; current segment
  Push $4 ; semicolon position
  Push $5 ; length

  ReadRegStr $1 HKCU "Environment" "Path"
  ${If} $1 == ""
    Goto done
  ${EndIf}

  StrCpy $2 ""
  loop:
    StrLen $5 $1
    ${If} $5 == 0
      Goto write
    ${EndIf}
    StrCpy $4 0
    find_semi:
      StrCpy $3 $1 1 $4
      ${If} $3 == ";"
        Goto got_semi
      ${EndIf}
      ${If} $3 == ""
        Goto got_semi
      ${EndIf}
      IntOp $4 $4 + 1
      Goto find_semi
    got_semi:
    StrCpy $3 $1 $4
    IntOp $4 $4 + 1
    StrCpy $1 $1 "" $4

    ${If} $3 != ""
    ${AndIf} $3 != $0
      ${If} $2 == ""
        StrCpy $2 "$3"
      ${Else}
        StrCpy $2 "$2;$3"
      ${EndIf}
    ${EndIf}
    Goto loop

  write:
  WriteRegExpandStr HKCU "Environment" "Path" "$2"
  !insertmacro BroadcastEnvChange

  done:
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

; Case-insensitive StrContains: pushes needle if found in haystack, else "".
Function StrContainsCI
  Exch $1 ; needle
  Exch
  Exch $0 ; haystack
  Push $2
  Push $3
  Push $4
  Push $5

  StrLen $2 $0
  StrLen $3 $1
  StrCpy $4 0
  ${While} $4 <= $2
    StrCpy $5 $0 $3 $4
    ${If} $5 == $1
      StrCpy $0 $1
      Goto sc_done
    ${EndIf}
    ${If} $5 == ""
      ${Break}
    ${EndIf}
    IntOp $4 $4 + 1
  ${EndWhile}
  StrCpy $0 ""

  sc_done:
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Exch $0
FunctionEnd

Function .onInit
  !if "${Arch}" == "arm64"
    ; Allow ARM64 Windows only when explicitly built for arm64
  !else
    ${IfNot} ${RunningX64}
      MessageBox MB_ICONSTOP|MB_OK "${NameLong} (${Arch}) requires 64-bit Windows."
      Abort
    ${EndIf}
  !endif
FunctionEnd

; ---------------------------------------------------------------------------
; Installer sections
; ---------------------------------------------------------------------------

Section "!${NameLong} (Required)" SecCore
  SectionIn RO

  SetOutPath "$INSTDIR"
  File /r "${SourceDir}\*.*"

  ; Start Menu shortcut
  CreateDirectory "$SMPROGRAMS\${NameLong}"
  CreateShortcut "$SMPROGRAMS\${NameLong}\${NameLong}.lnk" "$INSTDIR\${ApplicationName}.exe" "" "$INSTDIR\${ApplicationName}.exe" 0

  ; App Paths (Win+R -> hive)
  WriteRegStr HKCU "${REG_APP_PATHS}" "" "$INSTDIR\${ApplicationName}.exe"

  ; URL protocol (hive://)
  WriteRegStr HKCU "Software\Classes\${URL_PROTOCOL}" "" "URL:${NameLong}"
  WriteRegStr HKCU "Software\Classes\${URL_PROTOCOL}" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\${URL_PROTOCOL}\DefaultIcon" "" "$INSTDIR\${ApplicationName}.exe,0"
  WriteRegStr HKCU "Software\Classes\${URL_PROTOCOL}\shell\open\command" "" '"$INSTDIR\${ApplicationName}.exe" "%1"'

  ; Uninstaller & Add/Remove Programs metadata
  WriteUninstaller "$INSTDIR\Uninstall ${NameLong}.exe"
  WriteRegStr HKCU "${REG_UNINSTALL}" "DisplayName" "${NameLong} (User)"
  WriteRegStr HKCU "${REG_UNINSTALL}" "DisplayVersion" "${Version}"
  WriteRegStr HKCU "${REG_UNINSTALL}" "Publisher" "${NameLong}"
  WriteRegStr HKCU "${REG_UNINSTALL}" "URLInfoAbout" "https://github.com/v3nn7/hive"
  WriteRegStr HKCU "${REG_UNINSTALL}" "HelpLink" "https://github.com/v3nn7/hive/issues"
  WriteRegStr HKCU "${REG_UNINSTALL}" "URLUpdateInfo" "https://github.com/v3nn7/hive/releases"
  WriteRegStr HKCU "${REG_UNINSTALL}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${REG_UNINSTALL}" "DisplayIcon" "$INSTDIR\${ApplicationName}.exe"
  WriteRegStr HKCU "${REG_UNINSTALL}" "UninstallString" '"$INSTDIR\Uninstall ${NameLong}.exe"'
  WriteRegStr HKCU "${REG_UNINSTALL}" "QuietUninstallString" '"$INSTDIR\Uninstall ${NameLong}.exe" /S'
  WriteRegDWORD HKCU "${REG_UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${REG_UNINSTALL}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${REG_UNINSTALL}" "EstimatedSize" "$0"
SectionEnd

Section "Add to PATH (requires shell restart)" SecPath
  Push "$INSTDIR\bin"
  Call AddToUserPath
SectionEnd

Section /o "Create a desktop icon" SecDesktop
  CreateShortcut "$DESKTOP\${NameLong}.lnk" "$INSTDIR\${ApplicationName}.exe" "" "$INSTDIR\${ApplicationName}.exe" 0
SectionEnd

Section /o "Add 'Open with ${NameShort}' to file context menu" SecCtxFiles
  WriteRegExpandStr HKCU "Software\Classes\*\shell\${NameShort}" "" "Open with ${NameShort}"
  WriteRegExpandStr HKCU "Software\Classes\*\shell\${NameShort}" "Icon" "$INSTDIR\${ApplicationName}.exe"
  WriteRegExpandStr HKCU "Software\Classes\*\shell\${NameShort}\command" "" '"$INSTDIR\${ApplicationName}.exe" "%1"'
SectionEnd

Section /o "Add 'Open with ${NameShort}' to folder context menu" SecCtxFolders
  WriteRegExpandStr HKCU "Software\Classes\directory\shell\${NameShort}" "" "Open with ${NameShort}"
  WriteRegExpandStr HKCU "Software\Classes\directory\shell\${NameShort}" "Icon" "$INSTDIR\${ApplicationName}.exe"
  WriteRegExpandStr HKCU "Software\Classes\directory\shell\${NameShort}\command" "" '"$INSTDIR\${ApplicationName}.exe" "%V"'

  WriteRegExpandStr HKCU "Software\Classes\directory\background\shell\${NameShort}" "" "Open with ${NameShort}"
  WriteRegExpandStr HKCU "Software\Classes\directory\background\shell\${NameShort}" "Icon" "$INSTDIR\${ApplicationName}.exe"
  WriteRegExpandStr HKCU "Software\Classes\directory\background\shell\${NameShort}\command" "" '"$INSTDIR\${ApplicationName}.exe" "%V"'

  WriteRegExpandStr HKCU "Software\Classes\Drive\shell\${NameShort}" "" "Open with ${NameShort}"
  WriteRegExpandStr HKCU "Software\Classes\Drive\shell\${NameShort}" "Icon" "$INSTDIR\${ApplicationName}.exe"
  WriteRegExpandStr HKCU "Software\Classes\Drive\shell\${NameShort}\command" "" '"$INSTDIR\${ApplicationName}.exe" "%V"'
SectionEnd

Section "Install Antigravity CLI (agy)" SecAgy
  IfFileExists "$LOCALAPPDATA\agy\bin\agy.exe" agy_already_installed 0
  nsExec::ExecToStack 'where.exe agy'
  Pop $0
  Pop $1
  ${If} $0 == 0
    Goto agy_already_installed
  ${EndIf}

  DetailPrint "Installing Antigravity CLI (agy)..."
  nsExec::ExecToStack 'powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "irm https://antigravity.google/cli/install.ps1 | iex"'
  Pop $0
  Pop $1
  ${If} $0 != 0
    DetailPrint "Warning: Antigravity CLI (agy) installation failed (exit $0). Continuing Hive installation."
    MessageBox MB_ICONEXCLAMATION|MB_OK "Optional Antigravity CLI (agy) installation could not complete (exit $0).$\r$\nHive installation will continue normally.$\r$\nYou can install agy later from Settings -> AI Providers."
  ${Else}
    DetailPrint "Antigravity CLI (agy) installed successfully."
  ${EndIf}
  Goto agy_done

  agy_already_installed:
  DetailPrint "agy already installed"

  agy_done:
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "Installs ${NameLong} core files, Start Menu shortcut, and ${URL_PROTOCOL}:// protocol handler."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecPath} "Adds $INSTDIR\bin to your user PATH so you can run '${ApplicationName}' from a terminal."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Places a ${NameLong} shortcut on your desktop."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCtxFiles} "Adds 'Open with ${NameShort}' when right-clicking files in Explorer."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCtxFolders} "Adds 'Open with ${NameShort}' when right-clicking folders and drives in Explorer."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecAgy} "Optionally installs the Antigravity CLI (agy) for cli_bridge mode (skips if already installed)."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

; ---------------------------------------------------------------------------
; Uninstaller
; ---------------------------------------------------------------------------

Section "Uninstall"
  Push "$INSTDIR\bin"
  Call un.RemoveFromUserPath

  Delete "$DESKTOP\${NameLong}.lnk"
  Delete "$SMPROGRAMS\${NameLong}\${NameLong}.lnk"
  RMDir "$SMPROGRAMS\${NameLong}"

  DeleteRegKey HKCU "${REG_APP_PATHS}"
  DeleteRegKey HKCU "Software\Classes\${URL_PROTOCOL}"
  DeleteRegKey HKCU "Software\Classes\*\shell\${NameShort}"
  DeleteRegKey HKCU "Software\Classes\directory\shell\${NameShort}"
  DeleteRegKey HKCU "Software\Classes\directory\background\shell\${NameShort}"
  DeleteRegKey HKCU "Software\Classes\Drive\shell\${NameShort}"
  DeleteRegKey HKCU "${REG_UNINSTALL}"

  RMDir /r "$INSTDIR"
SectionEnd
