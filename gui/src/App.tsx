import { useEffect } from "react";
import { Toolbar } from "./components/Toolbar";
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
    }
  }, []);

  return (
    <div className="app">
      <Toolbar />
      <div className="app-body">
        <RequestList />
        <EditorPane />
        <ResponsePanel />
      </div>
    </div>
  );
}

export default App;
