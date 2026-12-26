; SPDX-License-Identifier: GPL-3.0-or-later
; The only install target is a private per-user folder. No machine-wide defaults.
Unicode True
RequestExecutionLevel user
SetCompressor zlib
ManifestDPIAware true
!include "MUI2.nsh"
!include "x64.nsh"
!include "FileFunc.nsh"
!include "Sections.nsh"
!define APPKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\io.github.udfora"
!define TYPES "Software\Classes\SystemFileAssociations"
!define OWNER "io.github.udfora.user.v1"
!define DEST "$LOCALAPPDATA\Programs\Udfora"
!define LINK "$SMPROGRAMS\Udfora.lnk"
Name "Udfora"
OutFile "Udfora-${VERSION}-${ARCH}-setup-unsigned.exe"
InstallDir "${DEST}"
VIProductVersion "${FILEVERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "ProductName" "Udfora"
VIAddVersionKey "FileDescription" "Udfora (${ARCH})"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Udfora contributors. GPL-3.0-or-later"
!define MUI_ICON "Udfora\udfora.ico"
!define MUI_UNICON "Udfora\udfora.ico"
!define MUI_WELCOMEPAGE_TEXT "$(Intro)"
!insertmacro MUI_PAGE_WELCOME
!define MUI_COMPONENTSPAGE_NODESC
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\udfora-desktop.exe"
!define MUI_FINISHPAGE_RUN_NOTCHECKED
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Turkish"

LangString MenuLang ${LANG_ENGLISH} "en"
LangString MenuLang ${LANG_TURKISH} "tr"
LangString Intro ${LANG_ENGLISH} "Close Udfora before continuing.$\r$\n$\r$\nThis unsigned test build installs Udfora for your account. You can add two Explorer commands in the next step. On Windows 11 choose Show more options.$\r$\n$\r$\nGPL-3.0-or-later. See LICENSE.txt and licenses.zip."
LangString Intro ${LANG_TURKISH} "Devam etmeden önce Udfora’yı kapatın.$\r$\n$\r$\nBu imzasız deneme sürümü Udfora’yı hesabınıza kurar. Sonraki adımda Dosya Gezgini’ne iki komut ekleyebilirsiniz. Windows 11’de Daha fazla seçenek göster’i seçin.$\r$\n$\r$\nGPL-3.0-or-later. LICENSE.txt ve licenses.zip dosyalarına bakın."
LangString Explorer ${LANG_ENGLISH} "Explorer right-click commands"
LangString Explorer ${LANG_TURKISH} "Dosya Gezgini sağ tıklama komutları"
LangString Conflict ${LANG_ENGLISH} "Check that you have the right build for your computer. An existing file or folder may also be in the way."
LangString Conflict ${LANG_TURKISH} "Bilgisayarınız için doğru sürümü seçtiğinizi kontrol edin. Mevcut bir dosya veya klasör de işleme engel olabilir."
LangString ExtraFiles ${LANG_ENGLISH} "Update stopped. Move your own files out of the Udfora installation folder before updating."
LangString ExtraFiles ${LANG_TURKISH} "Güncelleme durduruldu. Güncellemeden önce Udfora kurulum klasöründeki kişisel dosyalarınızı başka bir klasöre taşıyın."
LangString Failed ${LANG_ENGLISH} "Udfora could not finish. Close Udfora and check that your account can write to the installation folder and register Explorer commands. Then try again."
LangString Failed ${LANG_TURKISH} "İşlem tamamlanamadı. Udfora’yı kapatın. Hesabınızın kurulum klasörüne yazabildiğini ve Gezgin komutlarını kaydedebildiğini kontrol edip tekrar deneyin."

Var Updating
Var HadMenu

; Fixed list, including for uninstall. Never remove an entire user directory tree.
!macro DeletePayload folder
    Delete "${folder}\udfora-desktop.exe"
    Delete "${folder}\udfora.ico"
    Delete "${folder}\licenses.zip"
    Delete "${folder}\LICENSE.txt"
    Delete "${folder}\NOTICE.txt"
    Delete "${folder}\THIRD-PARTY-NOTICES.md"
    Delete "${folder}\README.md"
!macroend

!macro DeleteRemainder folder
    Delete "${folder}\udfora.exe"
    Delete "${folder}\Udfora.ini"
    Delete "${folder}\Uninstall.exe"
    RMDir "${folder}"
!macroend

!macro RemoveRegistration
    GetFileTime "${LINK}" $0 $1
    ReadRegStr $2 HKCU "${APPKEY}" "ShortcutTime"
    ${If} $2 == "$0.$1"
        Delete "${LINK}"
    ${EndIf}
    DeleteRegValue HKCU "${APPKEY}" "ShortcutTime"
    DeleteRegValue HKCU "${APPKEY}" "InstallLocation"
    DeleteRegValue HKCU "${APPKEY}" "DisplayName"
    DeleteRegValue HKCU "${APPKEY}" "DisplayIcon"
    DeleteRegValue HKCU "${APPKEY}" "DisplayVersion"
    DeleteRegValue HKCU "${APPKEY}" "UninstallString"
    DeleteRegValue HKCU "${APPKEY}" "NoRepair"
    DeleteRegValue HKCU "${APPKEY}" "NoModify"
    DeleteRegKey /ifempty HKCU "${APPKEY}"
!macroend

!macro VerifyOwner
    ReadRegStr $0 HKCU "${APPKEY}" "InstallLocation"
    StrCmp $0 "$INSTDIR" 0 conflict
    ReadINIStr $0 "$INSTDIR\Udfora.ini" "Package" "Owner"
    StrCmp $0 "${OWNER}" 0 conflict
    System::Call 'kernel32::GetFileAttributesW(w "$INSTDIR") i.r0'
    IntOp $0 $0 & 0x400
    IntCmp $0 0 0 conflict conflict
!macroend

!macro ReportFailure message
    MessageBox MB_ICONSTOP|MB_OK "$(${message})" /SD IDOK
    SetErrorLevel 1
    Abort
!macroend

; Check live commands so changes made in Settings survive an upgrade. Do not remove
; another copy's integration or require PowerShell to uninstall a menu-free package.
!macro ReadMenuState
    StrCpy $HadMenu 0
    StrCpy $0 0
    StrLen $2 '"$INSTDIR\udfora.exe" '
probe:
    EnumRegKey $1 HKCU "${TYPES}" $0
    StrCmp $1 "" probed
    ReadRegStr $3 HKCU "${TYPES}\$1\shell\UdforaConvert\command" ""
    StrCpy $3 $3 $2
    StrCmp $3 '"$INSTDIR\udfora.exe" ' present
    ReadRegStr $3 HKCU "${TYPES}\$1\shell\UdforaConvertOpen\command" ""
    StrCpy $3 $3 $2
    StrCmp $3 '"$INSTDIR\udfora.exe" ' present
    IntOp $0 $0 + 1
    Goto probe
present:
    StrCpy $HadMenu 1
probed:
    ClearErrors
!macroend

Section "Udfora"
    SectionIn RO
    StrCpy $Updating 0
    IfFileExists "$INSTDIR.next" conflict
    IfFileExists "$INSTDIR.previous" conflict
    IfFileExists "$INSTDIR" update
    IfFileExists "${LINK}" conflict
    ClearErrors
    EnumRegValue $0 HKCU "${APPKEY}" 0
    IfErrors stage conflict
update:
    !insertmacro VerifyOwner
    ; A directory swap must not move any unrelated files, even for an instant.
    ClearErrors
    FindFirst $0 $1 "$INSTDIR\*.*"
    IfErrors conflict
entry:
    StrCmp $1 "" checked
    StrCmp $1 "." next
    StrCmp $1 ".." next
    StrCmp $1 "udfora.exe" next
    StrCmp $1 "udfora-desktop.exe" next
    StrCmp $1 "udfora.ico" next
    StrCmp $1 "licenses.zip" next
    StrCmp $1 "LICENSE.txt" next
    StrCmp $1 "NOTICE.txt" next
    StrCmp $1 "THIRD-PARTY-NOTICES.md" next
    StrCmp $1 "README.md" next
    StrCmp $1 "Udfora.ini" next
    StrCmp $1 "Uninstall.exe" next
    FindClose $0
    !insertmacro ReportFailure ExtraFiles
next:
    FindNext $0 $1
    Goto entry
checked:
    FindClose $0
    StrCpy $Updating 1
stage:
    ClearErrors
    SetOutPath "$INSTDIR.next"
    IfErrors failed
    SetOverwrite off
    File "Udfora\*.*"
    WriteINIStr "$INSTDIR.next\Udfora.ini" "Package" "Owner" "${OWNER}"
    WriteUninstaller "$INSTDIR.next\Uninstall.exe"
    SetOutPath "$TEMP"
    IfErrors discard
    ${If} $Updating == 1
        Rename "$INSTDIR" "$INSTDIR.previous"
        IfErrors discard
    ${EndIf}
    Rename "$INSTDIR.next" "$INSTDIR"
    IfErrors restore
    ${If} $Updating == 0
        SetOutPath "$INSTDIR"
        CreateShortcut "${LINK}" "$INSTDIR\udfora-desktop.exe" "" "$INSTDIR\udfora.ico"
        GetFileTime "${LINK}" $0 $1
        WriteRegStr HKCU "${APPKEY}" "ShortcutTime" "$0.$1"
        SetOutPath "$TEMP"
    ${EndIf}
    WriteRegStr HKCU "${APPKEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${APPKEY}" "DisplayName" "Udfora"
    WriteRegStr HKCU "${APPKEY}" "DisplayIcon" "$INSTDIR\udfora.ico"
    WriteRegStr HKCU "${APPKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegDWORD HKCU "${APPKEY}" "NoRepair" 1
    WriteRegDWORD HKCU "${APPKEY}" "NoModify" 1
    IfErrors rollback
    Call ApplyMenuChoice
    StrCmp $0 "0" 0 rollback
    WriteRegStr HKCU "${APPKEY}" "DisplayVersion" "${VERSION}"
    ${If} $Updating == 1
        !insertmacro DeletePayload "$INSTDIR.previous"
        !insertmacro DeleteRemainder "$INSTDIR.previous"
    ${EndIf}
    Goto done
rollback:
    ${If} $Updating == 0
        !insertmacro RemoveRegistration
    ${EndIf}
    ClearErrors
    Rename "$INSTDIR" "$INSTDIR.next"
    IfErrors failed
restore:
    ${If} $Updating == 1
        Rename "$INSTDIR.previous" "$INSTDIR"
    ${EndIf}
discard:
    !insertmacro DeletePayload "$INSTDIR.next"
    !insertmacro DeleteRemainder "$INSTDIR.next"
failed:
    !insertmacro ReportFailure Failed
conflict:
    !insertmacro ReportFailure Conflict
done:
SectionEnd

; Registration is part of the preceding rollback boundary.
Section "$(Explorer)" SEC_EXPLORER
SectionEnd

Function ApplyMenuChoice
    ${If} ${SectionIsSelected} ${SEC_EXPLORER}
        nsExec::Exec /TIMEOUT=60000 '"$INSTDIR\udfora.exe" --lang $(MenuLang) menu install'
        Pop $0
    ${ElseIf} $HadMenu == 1
        nsExec::Exec /TIMEOUT=60000 '"$INSTDIR\udfora.exe" --lang $(MenuLang) menu uninstall'
        Pop $0
    ${Else}
        StrCpy $0 "0"
    ${EndIf}
FunctionEnd

Function .onInit
    SetShellVarContext current
    SetRegView 64
    StrCpy $INSTDIR "${DEST}"
    !if "${ARCH}" == "x86_64"
        ${IfNot} ${IsNativeAMD64}
    !else
        ${IfNot} ${IsNativeARM64}
    !endif
        !insertmacro ReportFailure Conflict
    ${EndIf}
    !insertmacro ReadMenuState
    ${If} ${FileExists} "$INSTDIR\Udfora.ini"
    ${AndIf} $HadMenu == 0
        !insertmacro UnselectSection ${SEC_EXPLORER}
    ${EndIf}
    ${GetParameters} $0
    ${GetOptions} $0 "/NOEXPLORER" $1
    ${IfNot} ${Errors}
        !insertmacro UnselectSection ${SEC_EXPLORER}
    ${EndIf}
FunctionEnd

Section "Uninstall"
    SetShellVarContext current
    SetRegView 64
    StrCmp $INSTDIR "${DEST}" 0 conflict
    !insertmacro VerifyOwner
    !insertmacro ReadMenuState
    ${If} $HadMenu == 1
        nsExec::Exec /TIMEOUT=60000 '"$INSTDIR\udfora.exe" --lang $(MenuLang) menu uninstall'
        Pop $0
        StrCmp $0 "0" 0 failed
    ${EndIf}
    ClearErrors
    !insertmacro DeletePayload "$INSTDIR"
    IfErrors failed
    Delete "$INSTDIR\udfora.exe"
    IfErrors failed
    !insertmacro RemoveRegistration
    Delete "$INSTDIR\Udfora.ini"
    Delete "$INSTDIR\Uninstall.exe"
    RMDir "$INSTDIR"
    Goto done
failed:
    !insertmacro ReportFailure Failed
conflict:
    !insertmacro ReportFailure Conflict
done:
SectionEnd
