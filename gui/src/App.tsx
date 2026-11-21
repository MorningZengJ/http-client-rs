import { useEffect } from "react";
import { Toolbar } from "./components/Toolbar";
import { WorkspaceTree } from "./components/WorkspaceTree";
import { RequestList } from "./components/RequestList";
import { EditorPane } from "./components/EditorPane";
import { ResponsePanel } from "./components/ResponsePanel";
import { useStore } from "./store";
import { isMockRequested, mockState } from "./mock";
import "./App.css";

function App() {
  useEffect(() => {
    if (isMockRequested()) {
      useStore.setState(mockState());
    } else {
      void useStore.getState().restoreSession();
    }
  }, []);

  return (
    <div className="app">
      <Toolbar />
      <div className="app-body">
        <div className="left-rail">
          <WorkspaceTree />
          <RequestList />
        </div>
        <EditorPane />
        <ResponsePanel />
      </div>
    </div>
  );
}

export default App;
