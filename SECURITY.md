# Seguridad

## Avisar de un problema

No abras un issue público. Usa **Security > Report a vulnerability** en este repositorio: el aviso
solo lo ve quien lo mantiene. Solo recibe correcciones la última versión publicada.

## Cómo se protege Drimitor

- **Actualizaciones:** solo por HTTPS, solo desde las Releases de este repositorio y solo si el SHA-256
  coincide con el que publica GitHub. El archivo queda bloqueado desde que se verifica hasta que termina.
- **Permisos:** el programa funciona sin ser administrador. Instalar, actualizar y desinstalar piden permiso
  y lo hace un proceso aparte.
- **DLL falsas:** Windows solo carga las DLL de Drimitor desde System32. Se comprueba en cada versión.
- **Driver:** PawnIO se descarga con la versión y el SHA-256 fijados en el código. Drimitor solo lee sensores.
- **Privacidad:** no recopila datos. Solo se conecta a GitHub, para buscar versiones y descargar el driver.

## Límites conocidos

- El instalador no tiene firma digital, así que Windows muestra "Editor desconocido".
- La confianza en las actualizaciones depende de la cuenta de GitHub que las publica.

Para comprobar que un instalador salió de este repositorio:

`gh attestation verify Drimitor-Setup-x.y.z.exe --repo JuanChamorroReyes/drimitor`
