set -u
R=src/inputs/steps/runners.rs
W=src/inputs/paths/strict/writers/runners.rs
try() {
  cp "$1" "$1.orig"
  python3 -c "import sys;p,o,n=sys.argv[1:4];s=open(p).read();assert s.count(o)==1,o;open(p,'w').write(s.replace(o,n))" "$1" "$2" "$3" || { echo "BADPATCH $4"; mv "$1.orig" "$1"; return; }
  if cargo test -q --test package_runners >/dev/null 2>&1; then echo "SURVIVED $4"; else echo "killed $4"; fi
  mv "$1.orig" "$1"
}
try $R 'if !(self.installed.iter().chain(&installed_here)).any(|dir| covers(root, dir, &declared))' 'if false' install_rule
try $R '                    installed_here.extend(moved_to.clone());' '' moved_to
try $R '                        self.files.insert(path);' '' lockfiles
try src/inputs/steps/actions.rs "            self.module_installs(run);" "" modules
try $R 'with_bins.as_ref().is_none_or(|with| with.contains(name))' 'true' hasbin
try $R '                .is_some_and(|json| !json["workspaces"].is_null()))' '.is_some_and(|_| false))' workspaces
try $R '                in_bin = true;' '' berry
try $R '        let open = "\"bin\": {";' '        let open = "\"nobin\": {";' bun
try $R '    last == bin || (last == "cli"' '    last == bin || (false' scope_cli
try $W '    Some(match local_first && name(&unpinned) == unpinned {' '    Some(match local_first {' range_tag
try $W '        } else if takes_next(text, PYTHON_VALUED) {
            words.next();' '        } else if false {' python_valued
try $W '        } else if takes_next(text, NODE_VALUED) {' '        } else if false {' node_valued
try $W '        ("uv", Some(("run", at))) => with_only(after(at)),' '' uv_run
