# DOCFiles

Gestor de archivos nativo, portable y rápido para Windows y Linux, hecho en Rust con `egui`.

**Estado:** fase 0 superada. Todavía no hay una versión utilizable como gestor de archivos.

- [Documento de requisitos (PRD)](docs/PRD.md): qué se quiere construir, fases y decisiones.
- [Prototipo de la fase 0](prototipos/fase0): arrastrar y soltar en Wayland, en ambos sentidos, y división de la ventana arrastrando pestañas.

## Compilar el prototipo

```sh
cd prototipos/fase0
cargo build --release
```

El prototipo solo escribe en la carpeta `prueba-docfiles`, que crea junto al ejecutable. No mueve, no borra y no sobrescribe nada.
