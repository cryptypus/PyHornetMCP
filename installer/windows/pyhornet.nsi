!include "MUI2.nsh"

Name "PyHornet 0.1.0"
OutFile "PyHornet-0.1.0-x64-setup.exe"
InstallDir "$LOCALAPPDATA\PyHornet"
InstallDirRegKey HKCU "Software\PyHornet" "InstallDir"
RequestExecutionLevel user

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "..\..\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "PyHornet CLI (pyhornet.exe)" SecCli
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "..\..\target\release\pyhornet.exe"
  File "..\..\LICENSE"
  File "..\..\README.md"
  SetOutPath "$INSTDIR\python-agent"
  File /r "..\..\python-agent\pyhornet_agent"
  WriteRegStr HKCU "Software\PyHornet" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\PyHornet" "Version" "0.1.0"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
SectionEnd

Section "PyHornet Studio (GUI)" SecStudio
  SetOutPath "$INSTDIR"
  File "..\..\studio\src-tauri\target\release\pyhornet-studio.exe"
  CreateDirectory "$SMPROGRAMS\PyHornet"
  CreateShortcut "$SMPROGRAMS\PyHornet\PyHornet Studio.lnk" "$INSTDIR\pyhornet-studio.exe"
SectionEnd

Section "Desktop Shortcut" SecDesktop
  CreateShortcut "$DESKTOP\PyHornet Studio.lnk" "$INSTDIR\pyhornet-studio.exe"
SectionEnd

Section "Uninstall"
  Delete "$DESKTOP\PyHornet Studio.lnk"
  RMDir /r "$SMPROGRAMS\PyHornet"
  RMDir /r "$INSTDIR\python-agent"
  Delete "$INSTDIR\pyhornet.exe"
  Delete "$INSTDIR\pyhornet-studio.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "Software\PyHornet"
SectionEnd
