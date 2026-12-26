#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:-1.0.0}"
PKG_NAME="kelime-oyunu-pardus"
BIN_NAME="kelime-oyunu"
ARCH="amd64"
WORK_DIR="build_deb_work/${PKG_NAME}_${VERSION}_${ARCH}"
OUT_DEB="${PKG_NAME}_${VERSION}_${ARCH}.deb"

echo "[1/4] Rust release derlemesi basliyor..."
cargo build --release

echo "[2/4] .deb klasor yapisi hazirlaniyor..."
rm -rf build_deb_work
mkdir -p \
  "${WORK_DIR}/DEBIAN" \
  "${WORK_DIR}/usr/bin" \
  "${WORK_DIR}/usr/share/${BIN_NAME}/assets/badges" \
  "${WORK_DIR}/usr/share/${BIN_NAME}/assets/fonts" \
  "${WORK_DIR}/usr/share/applications" \
  "${WORK_DIR}/usr/share/pixmaps" \
  "${WORK_DIR}/usr/share/icons/hicolor/256x256/apps" \
  "${WORK_DIR}/etc/systemd/user"

cp packaging/DEBIAN/control "${WORK_DIR}/DEBIAN/control"
sed -i "s/^Version:.*/Version: ${VERSION}/" "${WORK_DIR}/DEBIAN/control"
cp packaging/DEBIAN/postinst "${WORK_DIR}/DEBIAN/postinst"
cp packaging/DEBIAN/prerm "${WORK_DIR}/DEBIAN/prerm"
chmod 0644 "${WORK_DIR}/DEBIAN/control"
chmod 0755 "${WORK_DIR}/DEBIAN/postinst" "${WORK_DIR}/DEBIAN/prerm"

cp "target/release/${BIN_NAME}" "${WORK_DIR}/usr/bin/${BIN_NAME}"
chmod 0755 "${WORK_DIR}/usr/bin/${BIN_NAME}"

cp -r assets/* "${WORK_DIR}/usr/share/${BIN_NAME}/assets/"

ICON_SRC="assets/icon.png"
if [ ! -f "${ICON_SRC}" ]; then
  ICON_SRC="assets/badges/2026.png"
fi
cp "${ICON_SRC}" "${WORK_DIR}/usr/share/pixmaps/${BIN_NAME}.png"
cp "${ICON_SRC}" "${WORK_DIR}/usr/share/icons/hicolor/256x256/apps/${BIN_NAME}.png"
chmod 0644 "${WORK_DIR}/usr/share/pixmaps/${BIN_NAME}.png" "${WORK_DIR}/usr/share/icons/hicolor/256x256/apps/${BIN_NAME}.png"

cp packaging/desktop/kelime-oyunu.desktop "${WORK_DIR}/usr/share/applications/kelime-oyunu.desktop"
cp packaging/systemd/kelime-oyunu-teneffus.service "${WORK_DIR}/etc/systemd/user/"
cp packaging/systemd/kelime-oyunu-teneffus.timer "${WORK_DIR}/etc/systemd/user/"
chmod 0644 "${WORK_DIR}/usr/share/applications/kelime-oyunu.desktop"
chmod 0644 "${WORK_DIR}/etc/systemd/user/kelime-oyunu-teneffus."*

echo "[3/4] .deb paketi olusturuluyor..."
dpkg-deb --build --root-owner-group "${WORK_DIR}" "${OUT_DEB}"

echo "[4/4] Tamamlandi: ${OUT_DEB}"
ls -lh "${OUT_DEB}"
