//! The local plan as text.

use super::WorkflowPlan;

/// The plan as text: each workflow, then each job with its verdict, its key or hash, and why.
pub fn render(plans: &[WorkflowPlan]) -> String {
    let mut out = String::new();
    for plan in plans {
        let planner = if plan.planner {
            "planned by `cigen_plan`"
        } else {
            "no planner"
        };
        out.push_str(&format!("Workflow `{}` ({planner})\n", plan.name));
        for job in &plan.jobs {
            out.push_str(&format!("  {}: {}", job.id, job.verdict.label()));
            match (&job.key, &job.hash) {
                (Some(key), _) => out.push_str(&format!(" {key}")),
                (None, Some(hash)) => out.push_str(&format!(" (hash {hash})")),
                (None, None) => {}
            }
            out.push_str(&format!("\n    {}\n", job.reason));
        }
    }
    out.push_str(
        "\nThe pass store isn't read locally: a job that looks up its key skips only if CI finds a pass there.\n",
    );
    out
}
