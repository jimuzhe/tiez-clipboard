import { useEffect, useState, useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ChevronDown, ChevronRight, FolderOpen, RefreshCw } from "lucide-react";
import { SettingSwitch } from "../SettingControls";
import {
    getPluginState,
    loadPlugins,
    setPluginEnabled,
    subscribePlugins,
} from "../../../plugins/pluginEngine";

interface PluginsSettingsGroupProps {
    t: (key: string) => string;
    collapsed: boolean;
    onToggle: () => void;
}

const PluginsSettingsGroup = ({ t, collapsed, onToggle }: PluginsSettingsGroupProps) => {
    const pluginState = useSyncExternalStore(subscribePlugins, getPluginState);
    const [reloading, setReloading] = useState(false);

    useEffect(() => {
        if (!pluginState.loaded) {
            void loadPlugins();
        }
    }, [pluginState.loaded]);

    const reload = async () => {
        setReloading(true);
        try {
            await loadPlugins();
        } finally {
            setReloading(false);
        }
    };

    return (
        <div className={`settings-group ${collapsed ? 'collapsed' : ''}`}>
            <button type="button" className="group-header" aria-expanded={!collapsed} onClick={onToggle}>
                <div className="group-header-title">
                    <h3>{t('plugins_settings')}</h3>
                </div>
                {collapsed ? <ChevronRight size={16} /> : <ChevronDown size={16} />}
            </button>
            {!collapsed && (
                <div className="group-content">
                    <div className="settings-notice">
                        <span>{t('plugins_hint')}</span>
                    </div>
                    <div className="settings-notice">
                        <span>{t('plugins_risk_hint')}</span>
                    </div>
                    <div className="setting-item">
                        <div className="item-label-group">
                            <span className="item-label">{t('plugins_folder')}</span>
                            <span className="item-desc">{t('plugins_folder_hint')}</span>
                        </div>
                        <div style={{ display: 'flex', gap: 8 }}>
                            <button
                                type="button"
                                className="settings-action-button settings-action-button--small"
                                onClick={() => { void invoke('open_plugins_dir').catch(console.error); }}
                            >
                                <FolderOpen size={14} /> {t('plugins_open_folder')}
                            </button>
                            <button
                                type="button"
                                className="settings-action-button settings-action-button--small"
                                disabled={reloading}
                                onClick={() => { void reload(); }}
                            >
                                <RefreshCw size={14} /> {t('plugins_reload')}
                            </button>
                        </div>
                    </div>
                    {pluginState.plugins.length === 0 && (
                        <div className="setting-item">
                            <span className="item-desc">{t('plugins_empty')}</span>
                        </div>
                    )}
                    {pluginState.plugins.map((plugin) => {
                        const error = pluginState.errors[plugin.fileName];
                        const meta = [plugin.version && `v${plugin.version}`, plugin.author, plugin.fileName]
                            .filter(Boolean)
                            .join(' · ');
                        return (
                            <div className="setting-item" key={plugin.fileName}>
                                <div className="item-label-group">
                                    <span className="item-label">{plugin.name}</span>
                                    {plugin.description && (
                                        <span className="item-desc">{plugin.description}</span>
                                    )}
                                    <span className="item-desc">{meta}</span>
                                    {error && (
                                        <span className="item-desc" style={{ color: 'var(--danger, #d33)' }}>
                                            {t('plugins_load_error')}: {error}
                                        </span>
                                    )}
                                </div>
                                <SettingSwitch
                                    checked={pluginState.enabled.includes(plugin.fileName)}
                                    onChange={(e) => {
                                        void setPluginEnabled(plugin.fileName, e.target.checked)
                                            .catch(console.error);
                                    }}
                                />
                            </div>
                        );
                    })}
                </div>
            )}
        </div>
    );
};

export default PluginsSettingsGroup;
