; The setup program of Crontray for Windows (Inno Setup 6.3 or later).
; Compiled by package.ps1, which gives Version, Files and Output.

#define Channel "Microsoft-Windows-TaskScheduler/Operational"
#define AppUserModelId "io.github.gddario.Crontray"
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"
#define ApprovedKey "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"

[Setup]
AppId={{6E0C4B1D-5B0E-4E0B-9C55-1B1C7F2D9A34}
AppName=Crontray
AppVersion={#Version}
AppVerName=Crontray {#Version}
AppPublisher=Crontray
AppPublisherURL=https://github.com/GDDario/crontray
AppSupportURL=https://github.com/GDDario/crontray/issues
DefaultDirName={autopf}\Crontray
DisableProgramGroupPage=yes
; For the current user without an administrator, or for all users as one.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
; Crontray is asked to exit in the code below.
CloseApplications=no
; The entries of the current user are removed also after an installation for all.
UsedUserAreasWarning=no
SetupIconFile=crontray.ico
UninstallDisplayIcon={app}\crontray.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; The language of Windows, without asking unless there is none for it.
ShowLanguageDialog=auto
OutputDir={#Output}
OutputBaseFilename=Crontray-{#Version}-x64-setup

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "pt"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[CustomMessages]
en.Monitoring=To see every run of every task, and not only the last one:
en.History=Turn on &task history in Windows
en.HistoryAsk=Turn on &task history in Windows (asks for an administrator)
en.HistoryRuns=Turning on task history...
en.HistoryFailed=Task history could not be turned on. You can try again in the menu of the Crontray icon.
en.Startup=Startup:
en.Autostart=Start Crontray when I &sign in
en.Launch=Start Crontray
pt.Monitoring=Para ver todas as execuções das tarefas, e não só a última:
pt.History=Ativar o histórico de &tarefas do Windows
pt.HistoryAsk=Ativar o histórico de &tarefas do Windows (pede um administrador)
pt.HistoryRuns=Ativando o histórico de tarefas...
pt.HistoryFailed=Não foi possível ativar o histórico de tarefas. Você pode tentar de novo no menu do ícone do Crontray.
pt.Startup=Inicialização:
pt.Autostart=Iniciar o Crontray quando eu &entrar no Windows
pt.Launch=Iniciar o Crontray

[Tasks]
; One of the two, and none when it is on already.
Name: "history"; Description: "{cm:History}"; GroupDescription: "{cm:Monitoring}"; Check: IsHistoryOff and IsAdmin
Name: "historyask"; Description: "{cm:HistoryAsk}"; GroupDescription: "{cm:Monitoring}"; Flags: unchecked; Check: IsHistoryOff and not IsAdmin
; Not for all users: setup may then run as somebody else.
Name: "autostart"; Description: "{cm:Autostart}"; GroupDescription: "{cm:Startup}"; Flags: unchecked; Check: not IsAdminInstallMode

[Files]
Source: "{#Files}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "crontray.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Crontray"; Filename: "{app}\crontray.exe"; IconFilename: "{app}\crontray.ico"; AppUserModelID: "{#AppUserModelId}"

[Registry]
Root: HKCU; Subkey: "{#RunKey}"; ValueType: string; ValueName: "Crontray"; ValueData: """{app}\crontray.exe"""; Tasks: autostart; Check: IsRunEntryOurs
Root: HKCU; Subkey: "{#ApprovedKey}"; ValueType: none; ValueName: "Crontray"; Flags: deletevalue; Tasks: autostart; Check: IsRunEntryOurs

[Run]
Filename: "{app}\crontray.exe"; Description: "{cm:Launch}"; Flags: postinstall nowait skipifsilent runasoriginaluser

[Code]
const
  WM_ENDSESSION = $16;
  ENDSESSION_CLOSEAPP = 1;
  ERROR_CANCELLED = 1223;

{ Whether Windows records what tasks do. Without an answer it is offered. }
function IsHistoryOff: Boolean;
var
  Enabled: Cardinal;
begin
  Result := not (RegQueryDWordValue(HKLM64,
    'SOFTWARE\Microsoft\Windows\CurrentVersion\WINEVT\Channels\{#Channel}',
    'Enabled', Enabled) and (Enabled = 1));
end;

{ Whether the entry is missing or starts a crontray.exe, wherever it is. }
function IsRunEntryOurs: Boolean;
var
  Command: String;
begin
  Result := not RegQueryStringValue(HKCU, '{#RunKey}', 'Crontray', Command);
  if not Result then begin
    Command := Trim(Command);
    if Copy(Command, 1, 1) = '"' then begin
      Delete(Command, 1, 1);
      if Pos('"', Command) > 0 then
        Command := Copy(Command, 1, Pos('"', Command) - 1);
    end;
    Result := CompareText(ExtractFileName(Command), 'crontray.exe') = 0;
  end;
end;

{ Asks the running Crontray of this user to exit, as Windows does when the user
  signs out, and waits for it. }
procedure CloseCrontray;
var
  Window: HWND;
  Waited: Integer;
begin
  Window := FindWindowByClassName('CrontrayTray');
  if Window = 0 then
    exit;
  PostMessage(Window, WM_ENDSESSION, 1, ENDSESSION_CLOSEAPP);
  Waited := 0;
  while (FindWindowByClassName('CrontrayTray') <> 0) and (Waited < 10000) do begin
    Sleep(100);
    Waited := Waited + 100;
  end;
  { The process ends a moment after its window. }
  Sleep(1000);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CloseCrontray;
  Result := '';
end;

{ ADR 0008: the event log tool of Windows, with fixed arguments. }
procedure TurnOnHistory(Verb: String);
var
  Code: Integer;
begin
  WizardForm.StatusLabel.Caption := CustomMessage('HistoryRuns');
  if ShellExec(Verb, ExpandConstant('{sys}\wevtutil.exe'),
    'set-log {#Channel} /enabled:true /quiet:true', '', SW_HIDE, ewWaitUntilTerminated, Code)
    and (Code = 0) then
    exit;
  Log(Format('Task history was not turned on: %d', [Code]));
  { Declining is a choice, not a problem. }
  if Code <> ERROR_CANCELLED then
    SuppressibleMsgBox(CustomMessage('HistoryFailed'), mbInformation, MB_OK, IDOK);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep <> ssPostInstall then
    exit;
  if WizardIsTaskSelected('history') then
    TurnOnHistory('open')
  else if WizardIsTaskSelected('historyask') then
    TurnOnHistory('runas');
end;

{ What Crontray itself registered for this user. The settings of the user, and
  task history, stay. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    CloseCrontray;
  if CurUninstallStep = usPostUninstall then begin
    if IsRunEntryOurs then begin
      RegDeleteValue(HKCU, '{#RunKey}', 'Crontray');
      RegDeleteValue(HKCU, '{#ApprovedKey}', 'Crontray');
    end;
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\AppUserModelId\{#AppUserModelId}');
  end;
end;
