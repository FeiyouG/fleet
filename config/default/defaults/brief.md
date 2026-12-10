Task {slug} in {repo}: branch {branch} (base {base}){review}.
Goal: {goal}
Context: {context}
You are {workspace} on {machine}, in your own checkout on local branch {local_branch}.
Plain git push and git pull use {branch} on the forge. Never force-push, never push another branch, never open another merge request: the task has one.
Also on this task: {coworkers}
To take a coworker's commits on this machine: git merge <their local branch>. On another machine: they push, you git pull.
