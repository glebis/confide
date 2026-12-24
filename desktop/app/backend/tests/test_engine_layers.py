

def test_gliner_readiness_checks_protobuf():
    # GLiNER's tokenizer needs protobuf at run time; without it every scan fails while status says "ready".
    import engine
    spec = engine.LAYERS["gliner"]
    assert "protobuf==7.37.1" in spec["pip"]
    assert "google.protobuf" in spec["imports"]
