; Crochets de l'installateur Windows (NSIS) de Veldra Mesh.
;
; Avant d'installer, vérifie que ce PC peut exécuter la version contenue dans
; l'installateur (64 bits, 32 bits ou ARM64). Sans cette vérification,
; l'installation « réussit » sur un Windows 32 bits ou un PC ARM sous
; Windows 10, puis Windows refuse de lancer Veldra Mesh avec « Cette
; application ne peut pas s'exécuter sur votre PC ». La version 32 bits
; fonctionne partout et n'a pas besoin de vérification.
;
; L'architecture réelle du processeur est lue dans le registre (clé non
; redirigée pour un programme 32 bits) : AMD64, ARM64 ou x86.

!macro VELDRA_ARCH_NATIVE out
  ReadRegStr ${out} HKLM "SYSTEM\CurrentControlSet\Control\Session Manager\Environment" "PROCESSOR_ARCHITECTURE"
  ${If} ${out} == ""
    ReadEnvStr ${out} "PROCESSOR_ARCHITEW6432"
  ${EndIf}
  ${If} ${out} == ""
    ReadEnvStr ${out} "PROCESSOR_ARCHITECTURE"
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  Push $0
  Push $1
  !insertmacro VELDRA_ARCH_NATIVE $0
  ReadRegStr $1 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion" "CurrentBuildNumber"
  !if "${ARCH}" == "x64"
    ${If} $0 == "x86"
      MessageBox MB_ICONSTOP|MB_OK "Ce PC fonctionne avec Windows 32 bits, et cet installateur contient la version 64 bits.$\r$\n$\r$\nTéléchargez « Veldra-Mesh-…-Windows-32bits-installateur.exe » sur la page des versions.$\r$\n$\r$\nThis PC runs 32-bit Windows: download the 32-bit installer instead." /SD IDOK
      Abort "Windows 32 bits non pris en charge."
    ${ElseIf} $0 == "ARM64"
    ${AndIf} $1 < 22000
      MessageBox MB_ICONSTOP|MB_OK "Ce PC a un processeur ARM et Windows 10, qui ne peut pas exécuter cette version (x64).$\r$\n$\r$\nTéléchargez « Veldra-Mesh-…-Windows-ARM64-installateur.exe » sur la page des versions.$\r$\n$\r$\nThis PC has an ARM processor: download the Windows ARM64 installer instead." /SD IDOK
      Abort "Processeur ARM : installateur ARM64 requis."
    ${EndIf}
  !else if "${ARCH}" == "arm64"
    ${If} $0 != "ARM64"
      MessageBox MB_ICONSTOP|MB_OK "Cet installateur est réservé aux PC à processeur ARM (Snapdragon…).$\r$\n$\r$\nTéléchargez « Veldra-Mesh-…-Windows-installateur.exe » (64 bits) ou « …-Windows-32bits-installateur.exe » (32 bits) sur la page des versions.$\r$\n$\r$\nThis installer is for ARM PCs only: download the 64-bit or 32-bit Windows installer." /SD IDOK
      Abort "Installateur ARM64 sur un PC non ARM."
    ${EndIf}
  !endif
  ; Le service (veldrad.exe) tourne à part de la fenêtre : l'installateur ne
  ; ferme que veldra.exe. Resté ouvert, veldrad.exe ne pouvait pas être
  ; remplacé ; en installation silencieuse (/S), l'erreur passait inaperçue :
  ; Windows affichait la nouvelle version, mais l'ancien service restait en
  ; place. On l'arrête donc avant de copier les fichiers (installation par
  ; utilisateur : seuls les processus de ce compte sont touchés).
  nsExec::Exec 'taskkill /F /IM veldrad.exe'
  Pop $0
  Sleep 1000
  Pop $1
  Pop $0
!macroend
