; Unsigned per-user installer. Build: ISCC /DAppVersion=1.7.1 /DSourceDir=<dir with ddc-app.exe, ddc.exe, docs> /DOutDir=<out> ddc.iss
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "."
#endif
#ifndef OutDir
  #define OutDir "."
#endif

[Setup]
AppId={{6F1D2B7A-3C4E-4B8A-9D52-0DC0F5E1A7C3}
AppName=OpenConstructionDesign
AppVersion={#AppVersion}
AppPublisher=DataDrivenConstruction UG (haftungsbeschränkt)
AppContact=info@datadrivenconstruction.io
AppPublisherURL=https://github.com/datadrivenconstruction/OpenConstructionDesign
DefaultDirName={autopf}\OpenConstructionDesign
DefaultGroupName=OpenConstructionDesign
DisableProgramGroupPage=yes
; per-user by default (no admin); the dialog lets the user choose all-users
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
OutputDir={#OutDir}
OutputBaseFilename=OpenConstructionDesign-{#AppVersion}-windows-x64-setup
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
Compression=lzma2
SolidCompression=yes
UninstallDisplayName=OpenConstructionDesign
UninstallDisplayIcon={app}\ddc-app.exe
ChangesAssociations=yes
WizardStyle=modern
SetupIconFile={#SourcePath}\..\..\crates\app\data\brand\design-appicon.ico
VersionInfoCompany=DataDrivenConstruction UG (haftungsbeschränkt)
VersionInfoCopyright=Copyright © 2026 Artem Boiko
VersionInfoProductName=OpenConstructionDesign
VersionInfoProductTextVersion={#AppVersion}
; the Windows language when the installer has it, else a choice with English preselected
ShowLanguageDialog=auto
; never close the program for the user: [Code] asks them to, so nothing unsaved is lost
CloseApplications=no

; only the translations the installed Inno Setup ships; a missing one is left out
[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
#if FileExists(CompilerPath + "Languages\Arabic.isl")
Name: "ar"; MessagesFile: "compiler:Languages\Arabic.isl"
#endif
#if FileExists(CompilerPath + "Languages\Bulgarian.isl")
Name: "bg"; MessagesFile: "compiler:Languages\Bulgarian.isl"
#endif
#if FileExists(CompilerPath + "Languages\Czech.isl")
Name: "cs"; MessagesFile: "compiler:Languages\Czech.isl"
#endif
#if FileExists(CompilerPath + "Languages\Danish.isl")
Name: "da"; MessagesFile: "compiler:Languages\Danish.isl"
#endif
#if FileExists(CompilerPath + "Languages\German.isl")
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
#endif
#if FileExists(CompilerPath + "Languages\Spanish.isl")
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
#endif
#if FileExists(CompilerPath + "Languages\Finnish.isl")
Name: "fi"; MessagesFile: "compiler:Languages\Finnish.isl"
#endif
#if FileExists(CompilerPath + "Languages\French.isl")
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
#endif
#if FileExists(CompilerPath + "Languages\Hebrew.isl")
Name: "he"; MessagesFile: "compiler:Languages\Hebrew.isl"
#endif
#if FileExists(CompilerPath + "Languages\Hungarian.isl")
Name: "hu"; MessagesFile: "compiler:Languages\Hungarian.isl"
#endif
#if FileExists(CompilerPath + "Languages\Italian.isl")
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"
#endif
#if FileExists(CompilerPath + "Languages\Japanese.isl")
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
#endif
#if FileExists(CompilerPath + "Languages\Korean.isl")
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"
#endif
#if FileExists(CompilerPath + "Languages\Dutch.isl")
Name: "nl"; MessagesFile: "compiler:Languages\Dutch.isl"
#endif
#if FileExists(CompilerPath + "Languages\Norwegian.isl")
Name: "no"; MessagesFile: "compiler:Languages\Norwegian.isl"
#endif
#if FileExists(CompilerPath + "Languages\Polish.isl")
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"
#endif
#if FileExists(CompilerPath + "Languages\Portuguese.isl")
Name: "pt"; MessagesFile: "compiler:Languages\Portuguese.isl"
#endif
#if FileExists(CompilerPath + "Languages\BrazilianPortuguese.isl")
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
#endif
#if FileExists(CompilerPath + "Languages\Russian.isl")
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
#endif
#if FileExists(CompilerPath + "Languages\Swedish.isl")
Name: "sv"; MessagesFile: "compiler:Languages\Swedish.isl"
#endif
#if FileExists(CompilerPath + "Languages\Thai.isl")
Name: "th"; MessagesFile: "compiler:Languages\Thai.isl"
#endif
#if FileExists(CompilerPath + "Languages\Turkish.isl")
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"
#endif
#if FileExists(CompilerPath + "Languages\Ukrainian.isl")
Name: "uk"; MessagesFile: "compiler:Languages\Ukrainian.isl"
#endif
#if FileExists(CompilerPath + "Languages\Uzbek.isl")
Name: "uz"; MessagesFile: "compiler:Languages\Uzbek.isl"
#endif
#if FileExists(CompilerPath + "Languages\ChineseSimplified.isl")
Name: "zh"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
#endif

[Tasks]
Name: assoc; Description: "{cm:AssocFileExtension,OpenConstructionDesign,.ddc}"
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#SourceDir}\ddc-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\ddc.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#SourceDir}\NOTICE"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#SourceDir}\AGENTS.md"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#SourceDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#SourceDir}\THIRD_PARTY_LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#SourceDir}\DATA_LICENSES.md"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\OpenConstructionDesign"; Filename: "{app}\ddc-app.exe"
Name: "{autoprograms}\{cm:UninstallProgram,OpenConstructionDesign}"; Filename: "{uninstallexe}"
Name: "{userdesktop}\OpenConstructionDesign"; Filename: "{app}\ddc-app.exe"; Tasks: desktopicon; Check: not IsAdminInstallMode
Name: "{commondesktop}\OpenConstructionDesign"; Filename: "{app}\ddc-app.exe"; Tasks: desktopicon; Check: IsAdminInstallMode

[InstallDelete]
; the English name of earlier versions, else two uninstall entries stay in another language
Type: files; Name: "{autoprograms}\Uninstall OpenConstructionDesign.lnk"

[Registry]
Root: HKA; Subkey: "Software\Classes\.ddc"; ValueType: string; ValueData: "OpenConstructionDesign.Project"; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: assoc
Root: HKA; Subkey: "Software\Classes\OpenConstructionDesign.Project"; ValueType: string; ValueData: "OpenConstructionDesign project"; Flags: uninsdeletekey; Tasks: assoc
Root: HKA; Subkey: "Software\Classes\OpenConstructionDesign.Project\DefaultIcon"; ValueType: string; ValueData: "{app}\ddc-app.exe,0"; Tasks: assoc
Root: HKA; Subkey: "Software\Classes\OpenConstructionDesign.Project\shell\open\command"; ValueType: string; ValueData: """{app}\ddc-app.exe"" ""%1"""; Tasks: assoc

[Run]
Filename: "{app}\ddc-app.exe"; Description: "{cm:LaunchProgram,OpenConstructionDesign}"; Flags: nowait postinstall skipifsilent

[Code]
// Windows does not let a running program file be opened for writing
function Locked(Path: String): Boolean;
var
  F: TFileStream;
begin
  Result := False;
  if not FileExists(Path) then exit;
  try
    F := TFileStream.Create(Path, fmOpenReadWrite or fmShareDenyNone);
    F.Free;
  except
    Result := True;
  end;
end;

function AppRunning(): Boolean;
begin
  Result := Locked(ExpandConstant('{app}\ddc-app.exe')) or Locked(ExpandConstant('{app}\ddc.exe'));
end;

// asks until the program is closed; False when the user gives up. A silent run never waits for an answer
function WaitUntilClosed(Text: String; Silent: Boolean): Boolean;
begin
  Result := True;
  while Result and AppRunning() do
    if Silent then Result := False
    else Result := SuppressibleMsgBox(Text, mbError, MB_OKCANCEL, IDCANCEL) = IDOK;
end;

// nothing has been copied yet when this returns a text: the installation stops whole
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Text: String;
begin
  Result := '';
  Text := FmtMessage(SetupMessage(msgSetupAppRunningError), ['OpenConstructionDesign']);
  if not WaitUntilClosed(Text, WizardSilent()) then Result := Text;
end;

function InitializeUninstall(): Boolean;
begin
  Result := WaitUntilClosed(FmtMessage(SetupMessage(msgUninstallAppRunningError), ['OpenConstructionDesign']), UninstallSilent());
end;
