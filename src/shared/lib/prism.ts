import "./prismManual";
import Prism from "prismjs";
// Core already has markup (HTML/XML), CSS, C-like and JavaScript.
// Order matters where a grammar extends another (typescript ← javascript, cpp ← c).
import "prismjs/components/prism-bash";
import "prismjs/components/prism-json";
import "prismjs/components/prism-sql";
import "prismjs/components/prism-yaml";
import "prismjs/components/prism-toml";
import "prismjs/components/prism-rust";
import "prismjs/components/prism-python";
import "prismjs/components/prism-go";
import "prismjs/components/prism-typescript";
import "prismjs/components/prism-java";
import "prismjs/components/prism-c";
import "prismjs/components/prism-cpp";

export default Prism;
