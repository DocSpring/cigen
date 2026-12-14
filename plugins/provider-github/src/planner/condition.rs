//! The job-level `if` the planner writes for the jobs it touches. What it reads from a job's own
//! `if` is in `cigen::planning::condition`, which `cigen plan` shares.
pub(super) use cigen::planning::condition::{
    configured_condition, decides_itself, own_condition, replace_success,
};

#[cfg(test)]
mod planned_tests {
    use super::super::Planning;
    use cigen::plugin::protocol::JobDefinition;
    use serde_yaml::Mapping;

    fn job(id: &str, needs: &[&str], condition: Option<&str>) -> JobDefinition {
        let mut job = JobDefinition {
            id: id.into(),
            config_id: id.into(),
            skip_mode: "planner".into(),
            skip_flow: true,
            needs: needs.iter().map(|need| need.to_string()).collect(),
            ..JobDefinition::default()
        };
        if let Some(condition) = condition {
            job.extra.insert("if".into(), format!("'{condition}'"));
        }
        job
    }

    fn rendered_if(jobs: &[JobDefinition], id: &str) -> String {
        let planning = Planning::new(jobs, None, "cigen_gate".into())
            .unwrap()
            .unwrap();
        let job = jobs.iter().find(|job| job.id == id).unwrap();
        let mut map = Mapping::new();
        if let Some(condition) = job.extra.get("if") {
            map.insert("if".into(), crate::yaml::parse_yaml_value(condition));
        }
        planning.plan(job, &mut map).unwrap();
        map["if"].as_str().unwrap().to_string()
    }

    #[test]
    fn success_in_a_planned_jobs_if_becomes_the_planners_need_clauses() {
        let jobs = [
            job("build", &[], None),
            job(
                "integ",
                &["build"],
                Some("success() && github.event_name == ''push''"),
            ),
        ];
        assert_eq!(
            rendered_if(&jobs, "integ"),
            // `build` is the plan's job 0 and `integ` job 1 (`Planning::output`).
            "${{ !cancelled() && needs.cigen_plan.outputs.plan_1 != 'skip' && \
             (((needs.build.result == 'success' || needs.cigen_plan.outputs.plan_0 == 'skip')) \
             && github.event_name == 'push') }}"
        );
        assert_eq!(
            rendered_if(&jobs, "build"),
            "${{ !cancelled() && needs.cigen_plan.outputs.plan_0 != 'skip' }}"
        );
    }
}
