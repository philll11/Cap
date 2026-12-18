; Builds the installer with Inno Setup 7. scripts/package.ps1 calls it with the version.

#ifndef AppVersion
  #error Pass /DAppVersion=x.y.z
#endif

[Setup]
; Windows recognises an upgrade by this id, so it never changes.
AppId={{D12A34BA-A1F0-443B-8901-3DE178AE646F}
AppName=Cap Screenshot
AppVersion={#AppVersion}
AppPublisher=philll11
AppPublisherURL=https://github.com/philll11/Cap
AppSupportURL=https://github.com/philll11/Cap/issues
VersionInfoVersion={#AppVersion}
; For the current user only, so no administrator is needed.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Cap Screenshot
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
SetupArchitecture=x64
ArchitecturesAllowed=x64compatible
MinVersion=10.0.19045
WizardStyle=modern dynamic
SetupIconFile=..\target\release\cap.ico
UninstallDisplayIcon={app}\cap-snip.exe
; Windows closes a running Cap before the files are replaced, and starts it again afterwards.
; Cap refuses as long as a screenshot has marks that would be lost.
CloseApplications=yes
RestartApplications=yes
OutputDir=..\dist
OutputBaseFilename=Cap-{#AppVersion}-setup-x64

[Files]
Source: "..\target\release\cap-snip.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD-PARTY-NOTICES.html"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Cap Screenshot"; Filename: "{app}\cap-snip.exe"; AppUserModelID: "philll11.CapScreenshot"

[Registry]
; Cap itself adds this value when the person chooses to start it at sign-in.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "CapScreenshot"; Flags: uninsdeletevalue dontcreatekey

[Run]
Filename: "{app}\cap-snip.exe"; Description: "Start Cap"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\cap-snip.exe"; Parameters: "--quit"; RunOnceId: "QuitCap"; Flags: waituntilterminated
