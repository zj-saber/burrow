"""View-preset dialogs (Settings itself is in settings_ui)."""
from __future__ import annotations

from PySide6.QtGui import QActionGroup
from PySide6.QtWidgets import (QDialog, QDialogButtonBox, QHBoxLayout, QInputDialog, QLabel, QListWidget,
                               QListWidgetItem, QMenu, QMessageBox, QPushButton, QVBoxLayout)

from .config import COLUMN_TITLES, Config


# ----- presets --------------------------------------------------------------
def add_preset_actions(menu: QMenu, config: Config, parent):
    """Fill a menu with the view presets (radio items) plus save/manage entries."""
    group = QActionGroup(menu)
    group.setExclusive(True)
    active = config.get("active_preset") if config.view_matches_active() else None
    for name in config.presets():
        a = menu.addAction(name)
        a.setCheckable(True)
        a.setChecked(name == active)
        group.addAction(a)
        a.triggered.connect(lambda _=False, n=name: config.apply_preset(n))
    menu.addSeparator()
    menu.addAction("Save current view as preset…").triggered.connect(
        lambda: save_preset_dialog(parent, config))
    menu.addAction("Manage presets…").triggered.connect(
        lambda: ManagePresetsDialog(config, parent).exec())


def save_preset_dialog(parent, config: Config):
    """Ask for a name and save the current layout as a view preset."""
    cols = ", ".join(COLUMN_TITLES[c] for c in config.view["columns"])
    suggested = config.get("active_preset") if config.is_user_preset(config.get("active_preset")) else ""
    name, ok = QInputDialog.getText(
        parent, "Save view preset",
        f"The preset stores the columns ({cols}), their widths, the sort order\n"
        "and folders-first. It is applied to every folder.\n\nPreset name:",
        text=suggested)
    name = name.strip()
    if not ok or not name:
        return
    if name in config.presets():
        if QMessageBox.question(parent, "Replace preset", f'Replace the preset "{name}"?') \
                != QMessageBox.StandardButton.Yes:
            return
    config.save_preset(name, config.view)


class ManagePresetsDialog(QDialog):
    """Rename and delete saved view presets."""
    def __init__(self, config: Config, parent=None):
        super().__init__(parent)
        self.config = config
        self.setWindowTitle("View presets")
        self.resize(420, 320)
        self.list = QListWidget()
        self.list.currentRowChanged.connect(self._sync)
        self.list.itemDoubleClicked.connect(lambda _: self._apply())
        self.b_apply = QPushButton("Apply")
        self.b_rename = QPushButton("Rename…")
        self.b_delete = QPushButton("Delete")
        self.b_apply.clicked.connect(self._apply)
        self.b_rename.clicked.connect(self._rename)
        self.b_delete.clicked.connect(self._delete)
        side = QVBoxLayout()
        for b in (self.b_apply, self.b_rename, self.b_delete):
            side.addWidget(b)
        side.addStretch(1)
        row = QHBoxLayout()
        row.addWidget(self.list, 1)
        row.addLayout(side)
        buttons = QDialogButtonBox(QDialogButtonBox.StandardButton.Close)
        buttons.rejected.connect(self.reject)
        lay = QVBoxLayout(self)
        lay.addLayout(row)
        lay.addWidget(QLabel("Built-in presets can't be removed. Deleting a customized built-in restores it."))
        lay.addWidget(buttons)
        self._fill()

    def _fill(self):
        self.list.clear()
        for name, p in self.config.presets().items():
            tag = ""
            if self.config.is_builtin(name):
                tag = "  (built-in, customized)" if self.config.is_user_preset(name) else "  (built-in)"
            cols = ", ".join(COLUMN_TITLES[c] for c in p["columns"])
            item = QListWidgetItem(f"{name}{tag}\n    {cols}")
            item.setData(256, name)
            self.list.addItem(item)
        self.list.setCurrentRow(0)

    def _name(self):
        item = self.list.currentItem()
        return item.data(256) if item else None

    def _sync(self, *_):
        n = self._name()
        user = bool(n) and self.config.is_user_preset(n)
        self.b_delete.setEnabled(user)
        self.b_rename.setEnabled(user and not self.config.is_builtin(n))
        self.b_apply.setEnabled(bool(n))

    def _apply(self):
        if self._name():
            self.config.apply_preset(self._name())

    def _rename(self):
        old = self._name()
        new, ok = QInputDialog.getText(self, "Rename preset", "New name:", text=old)
        new = new.strip()
        if ok and new and new != old:
            if new in self.config.presets():
                QMessageBox.warning(self, "Rename preset", f'A preset named "{new}" already exists.')
                return
            self.config.rename_preset(old, new)
            self._fill()

    def _delete(self):
        n = self._name()
        if n and QMessageBox.question(self, "Delete preset", f'Delete the preset "{n}"?') \
                == QMessageBox.StandardButton.Yes:
            self.config.delete_preset(n)
            self._fill()


# ----- settings -----------------------------------------------------------------
# Settings lives in settings_ui (sections, icons, pictures, search); kept importable from here.
from .settings_ui import SettingsDialog  # noqa: E402,F401
