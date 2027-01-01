; What SpiderCleaner adds to Tauri's installer for Windows (bundle.windows.nsis.installerHooks).
;
; The installer writes down its folder and its language under HKCU\Software\<publisher>\<product>. Tauri's
; uninstaller takes that key away only when the person ticks "Delete the application data", which a silent
; uninstall never does. The key is the installer's own note and no data of the person, so it goes with every
; uninstall. Only the two values the installer writes are removed, and a key only when nothing is left in it:
; other programs of the same publisher have their keys below the same one.
;
; An update (/UPDATE) keeps the key: the next version is installed into the same folder.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" ""
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" "Installer Language"
    DeleteRegKey /ifempty HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"
  ${EndIf}
!macroend
