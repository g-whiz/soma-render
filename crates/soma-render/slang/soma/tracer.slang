import soma.scene;

public struct Ray
{
    public float3 origin;
    public float3 direction;
    public float nearest;
    public float farthest;
}

public Hit closestHit(SceneData scene, Ray ray)
{
    RayDesc description;
    description.Origin = ray.origin;
    description.TMin = ray.nearest;
    description.Direction = ray.direction;
    description.TMax = ray.farthest;

    RayQuery<RAY_FLAG_NONE> query;
    query.TraceRayInline(scene.surfaces, RAY_FLAG_NONE, 0xFF, description);
    while (query.Proceed())
    {
    }

    Hit hit = {};
    if (query.CommittedStatus() == COMMITTED_TRIANGLE_HIT)
    {
        hit.isFound = true;
        hit.distance = query.CommittedRayT();
        hit.instance = query.CommittedInstanceID();
        hit.triangle = query.CommittedPrimitiveIndex();
    }
    return hit;
}
