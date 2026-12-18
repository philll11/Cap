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
Filename: "{app}\cap-snip.exe"; Description: "Start Cap"; Flags: nowait postinstall skipifsilent; Check: not IsRunning

[Code]
var
  Tries: Integer;

function InitializeSetup: Boolean;
begin
  { The window that receives messages from other copies of Cap. Without one, there is nothing to wait for later. }
  if FindWindowByClassName('CapScreenshot.Instance') <> 0 then
    Tries := 30;
  Result := True;
end;

{ Whether this version runs, by the title that instance::title gives to that window. Setup asks this right after
  Windows has started a Cap again that it closed for the upgrade, and Cap needs a moment to make its window. }
function IsRunning: Boolean;
begin
  Result := FindWindowByWindowName('Cap Screenshot {#AppVersion}') <> 0;
  while not Result and (Tries > 0) do
  begin
    Tries := Tries - 1;
    Sleep(100);
    Result := FindWindowByWindowName('Cap Screenshot {#AppVersion}') <> 0;
  end;
end;

{ Stops Cap, and gives the Print Screen key back to Windows when Cap has taken it. This step comes after the question
  whether to uninstall, and before anything is removed. A program that cannot start cannot be open either. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code: Integer;
begin
  if CurUninstallStep <> usAppMutexCheck then
    Exit;
  if not Exec(ExpandConstant('{app}\cap-snip.exe'), '--prepare-uninstall', '', SW_SHOWNORMAL, ewWaitUntilTerminated, Code) then
    Exit;
  if (Code <> 0) and (SuppressibleMsgBox('Cap did not close. It may have a screenshot with marks that are not saved. Uninstall anyway?',
    mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) <> IDYES) then
    Abort;
end;
