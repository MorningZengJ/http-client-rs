import { Toolbar } from "./components/Toolbar";
import { RequestList } from "./components/RequestList";
import { EditorPane } from "./components/EditorPane";
import { ResponsePanel } from "./components/ResponsePanel";
import "./App.css";

function App() {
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
