[Setup]
AppId=Printarium
AppName=Printarium
AppVersion={#Release}
AppPublisher=Printarium
AppPublisherURL=https://github.com/Printarium/Printarium
VersionInfoVersion={#Release}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
DefaultDirName={localappdata}\Programs\Printarium
DefaultGroupName=Printarium
DisableProgramGroupPage=yes
ChangesEnvironment=yes
WizardStyle=modern
SetupIconFile={#Payload}\assets\prtm.ico
UninstallDisplayIcon={app}\assets\prtm.ico
SolidCompression=yes

[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{group}\Printarium User Guide"; Filename: "{app}\printarium-user-guide-{#Release}.pdf"
Name: "{group}\Printarium samples"; Filename: "{app}"

[Code]
const
  Settings = 'Software\Printarium';

function EntryPosition(const Value, Entry: String): Integer;
begin
  Result := Pos(';' + Lowercase(Entry) + ';', ';' + Lowercase(Value) + ';');
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Entry, Value: String;
begin
  if CurStep <> ssPostInstall then Exit;
  Entry := ExpandConstant('{app}');
  RegQueryStringValue(HKCU, 'Environment', 'Path', Value);
  if EntryPosition(Value, Entry) > 0 then Exit;
  if Value <> '' then Value := Value + ';';
  if not RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Value + Entry) then
    RaiseException('Could not update the user Path.');
  RegWriteStringValue(HKCU, Settings, 'PathEntry', Entry);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Entry, Value: String;
  Index: Integer;
begin
  if CurUninstallStep <> usUninstall then Exit;
  { Only remove a directory that Setup added. Keep later user edits. }
  if not RegQueryStringValue(HKCU, Settings, 'PathEntry', Entry) then Exit;
  if Entry <> ExpandConstant('{app}') then Exit;
  if RegQueryStringValue(HKCU, 'Environment', 'Path', Value) then begin
    Index := EntryPosition(Value, Entry);
    if Index > 0 then begin
      if Index > 1 then Index := Index - 1;
      Delete(Value, Index, Length(Entry) + 1);
      if Value = '' then RegDeleteValue(HKCU, 'Environment', 'Path')
      else RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Value);
    end;
  end;
  RegDeleteValue(HKCU, Settings, 'PathEntry');
  RegDeleteKeyIfEmpty(HKCU, Settings);
end;
