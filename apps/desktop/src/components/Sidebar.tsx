import { DeepSeekMark, RadioIcon, SettingsIcon } from "./Icons";

export type AppPage = "deepseek" | "connection" | "settings";

const navigation = [
  { id: "deepseek", label: "DeepSeek", icon: DeepSeekMark },
  { id: "connection", label: "连接状态", icon: RadioIcon },
  { id: "settings", label: "设置", icon: SettingsIcon },
] as const;

export function Sidebar({ currentPage, onNavigate }: { currentPage: AppPage; onNavigate: (page: AppPage) => void }) {
  return (
    <aside className="app-sidebar">
      <div className="sidebar-brand" aria-label="codexhero">codexhero</div>
      <nav className="sidebar-navigation" aria-label="主要导航">
        {navigation.map(({ id, label, icon: Icon }) => (
          <button
            key={id}
            type="button"
            className={`sidebar-link ${currentPage === id ? "is-active" : ""}`}
            aria-current={currentPage === id ? "page" : undefined}
            onClick={() => onNavigate(id)}
            data-testid={`nav-${id}`}
          >
            <Icon size={id === "deepseek" ? 37 : 29} />
            <span>{label}</span>
          </button>
        ))}
      </nav>
    </aside>
  );
}
